mod support;

use std::process::Command;
use std::time::{Duration, Instant};

use app::ingest::{files, net};
use laravel::http::client::{self, FakeResponse};
use laravel::testing::prelude::*;
use support::noise;
use support::remote_only;

fn redirect(location: &str) -> FakeResponse {
    client::response().status(302).header("location", location)
}

#[laravel::test(app = remote_only)]
async fn private_and_special_addresses_are_rejected(_app: Application) -> laravel::Result<()> {
    for url in [
        "https://127.0.0.1/",
        "https://10.0.0.1/",
        "https://169.254.169.254/latest",
        "https://100.64.0.1/",
        "https://192.0.0.8/",
        "https://198.18.0.1/",
        "https://224.0.0.1/",
        "https://240.0.0.1/",
        "https://255.255.255.255/",
        "https://[::1]/",
        "https://[fe80::1]/",
        "https://[ff02::1]/",
        "https://[::ffff:10.0.0.1]/",
        "https://[::ffff:100.64.0.1]/",
        "https://0.0.0.0/",
        "https://localhost/",
        // 10.0.0.1 inside NAT64, IPv4-compatible and 6to4 addresses, and a site-local one.
        "https://[64:ff9b::a00:1]/",
        "https://[::a00:1]/",
        "https://[2002:a00:1::1]/",
        "https://[fec0::1]/",
        // Loopback and metadata inside the well-known NAT64 prefix, and the local-use NAT64 prefix.
        "https://[64:ff9b::7f00:1]/",
        "https://[64:ff9b::a9fe:a9fe]/",
        "https://[64:ff9b:1::5db8:d822]/",
        "https://[64:ff9b:1:ffff::1]/",
    ] {
        let error = net::check_url(url).await.expect_err(url);
        assert!(error.to_string().contains("private or local"), "{url}: {error}");
    }

    let error = net::check_url("http://93.184.216.34/").await.expect_err("http");
    assert!(error.to_string().contains("https"), "{error}");
    assert!(net::check_url("https://user:pw@93.184.216.34/").await.is_err());
    assert!(net::check_url("ftp://93.184.216.34/").await.is_err());

    assert!(
        net::check_url("https://[64:ff9b::5db8:d822]/").await.is_ok(),
        "NAT64 of a public address"
    );
    let (url, addresses) = net::check_url("https://93.184.216.34/x").await?;
    assert_eq!(url.path(), "/x");
    assert_eq!(addresses, ["93.184.216.34:443".parse()?]);
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn redirects_are_followed_and_rechecked(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with("93.184.216.34/a", redirect("/b"))
        .with("93.184.216.34/b", "ok")
        .with("93.184.216.34/to-metadata", redirect("http://169.254.169.254/"))
        .with("93.184.216.34/to-file", redirect("file:///etc/passwd"))
        .with("93.184.216.34/to-ftp", redirect("ftp://x/"))
        .with("93.184.216.34/loop-a", redirect("/loop-b"))
        .with("93.184.216.34/loop-b", redirect("/loop-a"));

    let page = net::fetch("https://93.184.216.34/a", 1000).await?;
    assert_eq!(page.body, b"ok");
    assert!(page.url.as_str().ends_with("/b"), "{}", page.url);

    let error = net::fetch("https://93.184.216.34/to-metadata", 1000)
        .await
        .expect_err("metadata");
    assert!(error.to_string().contains("private or local"), "{error}");
    http.assert_not_sent(|request| request.url().contains("169.254.169.254"));

    for url in ["https://93.184.216.34/to-file", "https://93.184.216.34/to-ftp"] {
        assert!(net::fetch(url, 1000).await.is_err(), "{url}");
    }
    http.assert_not_sent(|request| !request.url().starts_with("https://93.184.216.34/"));

    let error = net::fetch("https://93.184.216.34/loop-a", 1000)
        .await
        .expect_err("loop");
    assert!(error.to_string().contains("too many redirects"), "{error}");
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn body_over_the_cap_is_aborted(_app: Application) {
    let body = noise(2_000_000);
    let _http = client::fake()
        .with("93.184.216.34/sized", client::response().body(body.clone()))
        .with(
            "93.184.216.34/declared",
            client::response().header("content-length", "2000000").body(body),
        );

    for url in ["https://93.184.216.34/sized", "https://93.184.216.34/declared"] {
        let error = net::fetch(url, 1000).await.expect_err(url);
        assert!(error.to_string().contains("larger than 1000 bytes"), "{url}: {error}");
    }
}

#[laravel::test(app = remote_only)]
async fn fetch_optional_maps_404_and_410_to_none(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("93.184.216.34/missing", 404)
        .with("93.184.216.34/gone", 410)
        .with("93.184.216.34/broken", 500)
        .with("93.184.216.34/here", "here");

    assert!(
        net::fetch_optional("https://93.184.216.34/missing", 1000)
            .await?
            .is_none()
    );
    assert!(net::fetch_optional("https://93.184.216.34/gone", 1000).await?.is_none());
    assert!(net::fetch_optional("https://93.184.216.34/broken", 1000).await.is_err());
    assert!(net::fetch("https://93.184.216.34/missing", 1000).await.is_err());
    let page = net::fetch_optional("https://93.184.216.34/here", 1000).await?;
    assert_eq!(page.expect("page").body, b"here");
    Ok(())
}

#[test]
fn read_bounded_refuses_symlinks_fifos_and_big_files() {
    let dir = std::env::temp_dir()
        .join("context9-files")
        .join(laravel::str::ulid().to_string());
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.md");
    std::fs::write(&small, "# Small").unwrap();
    let link = dir.join("zero.md");
    std::os::unix::fs::symlink("/dev/zero", &link).unwrap();
    let fifo = dir.join("pipe.md");
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    let big = dir.join("big.md");
    std::fs::write(&big, "x".repeat(5000)).unwrap();

    assert_eq!(files::read_bounded(&small, 1000).unwrap(), b"# Small");
    assert!(files::read_bounded(&link, 1000).is_err());
    let started = Instant::now();
    assert!(files::read_bounded(&fifo, 1000).is_err());
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(files::read_bounded(&big, 1000).is_err());
    assert_eq!(files::read_head(&big, 1000).unwrap().len(), 1000);
    assert!(files::read_head(&link, 1000).is_err());
    assert_eq!(files::dir_size(&dir).unwrap(), 7 + 5000);

    std::fs::remove_dir_all(&dir).unwrap();
}
