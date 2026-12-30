use app::feeds::rubygems::Rubygems;
use app::feeds::{Feed, Limits, Pulled, Release};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;

/// The end of the versions file from `OFFSET`, cut in the middle of its last line.
/// Starts with the newline before `OFFSET`, which a ranged GET asks for too.
const TAIL: &str = concat!("\n", include_str!("fixtures/feeds/rubygems-versions-tail.txt"));
const OFFSET: u64 = 26_069_816;
const LENGTH: u64 = 26_072_757;
const ETAG: &str = "\"6d4ec5de7e0ed78c3fcec490e87c61a5\"";

const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

/// A versions file `length` bytes long whose ranged GET answers `status` with `body`.
fn versions(length: u64, status: u16, body: &'static str) -> client::HttpFake {
    client::fake().with("rubygems.org/versions", move |request: &Request| {
        if request.method() == "HEAD" {
            client::response()
                .header("etag", ETAG)
                .header("content-length", &length.to_string())
        } else {
            client::response().status(status).body(body)
        }
    })
}

fn release(name: &str, version: &str) -> Release {
    Release {
        registry: "rubygems",
        name: name.to_owned(),
        version: version.to_owned(),
    }
}

async fn pull_from(offset: u64, limits: Limits) -> laravel::Result<Pulled> {
    Rubygems.pull(Some(&offset.to_string()), None, &limits).await
}

#[laravel::test]
async fn first_run_stores_the_length_and_emits_nothing(_app: Application) -> laravel::Result<()> {
    let http = versions(LENGTH, 206, TAIL);

    let pulled = Rubygems.pull(None, None, &LIMITS).await?;

    assert_eq!(pulled.cursor, LENGTH.to_string());
    assert_eq!(pulled.etag.as_deref(), Some(ETAG));
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test]
async fn appended_lines_become_releases_and_the_offset_advances_by_whole_lines(
    _app: Application,
) -> laravel::Result<()> {
    let http = versions(LENGTH, 206, TAIL);

    let pulled = pull_from(OFFSET, LIMITS).await?;

    assert_eq!(pulled.releases.len(), 17);
    assert_eq!(pulled.releases[0], release("leptris", "1.10.31.0"));
    assert_eq!(pulled.releases[16], release("public-ai-install", "1.0.85"));
    let whole = TAIL.rfind('\n').expect("lines") as u64;
    assert_eq!(pulled.cursor, (OFFSET + whole).to_string());
    // The file goes on past what was read, so its etag must not stop the next pull.
    assert!(!pulled.caught_up);
    assert_eq!(pulled.etag, None);
    http.assert_sent(|request| {
        request.header("range") == Some(format!("bytes={}-{}", OFFSET - 1, OFFSET + 999_999).as_str())
    });
    Ok(())
}

#[laravel::test]
async fn reading_to_the_end_keeps_the_etag(_app: Application) -> laravel::Result<()> {
    let body = "\na 1.0,2.0 aaaa\n";
    let _http = versions(99 + body.len() as u64, 206, body);

    let pulled = pull_from(100, LIMITS).await?;

    assert_eq!(pulled.releases, [release("a", "2.0")]);
    assert!(pulled.caught_up);
    assert_eq!(pulled.etag.as_deref(), Some(ETAG));
    Ok(())
}

#[laravel::test]
async fn a_yank_is_ignored(_app: Application) -> laravel::Result<()> {
    let body = "gone -1.0 aaaa\nmixed 2.0,-1.0 bbbb\n";
    let _http = versions(body.len() as u64, 206, body);

    let pulled = pull_from(0, LIMITS).await?;

    assert_eq!(pulled.releases, [release("mixed", "2.0")]);
    assert_eq!(pulled.cursor, body.len().to_string());
    Ok(())
}

#[laravel::test]
async fn a_rewritten_file_resets_the_offset(_app: Application) -> laravel::Result<()> {
    let http = versions(500, 206, TAIL);

    let pulled = pull_from(OFFSET, LIMITS).await?;

    assert_eq!(pulled.cursor, "500");
    assert_eq!(pulled.etag.as_deref(), Some(ETAG));
    assert!(pulled.releases.is_empty());
    assert!(pulled.gap);
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test]
async fn a_rebuilt_file_longer_than_the_offset_is_a_gap(_app: Application) -> laravel::Result<()> {
    let http = versions(500, 206, "0 aaaa\nb 1.0 bbbb\n");

    let pulled = pull_from(100, LIMITS).await?;

    assert!(pulled.gap);
    assert!(pulled.releases.is_empty());
    assert_eq!((pulled.cursor.as_str(), pulled.etag.as_deref()), ("500", Some(ETAG)));
    http.assert_sent(|request| {
        request
            .header("range")
            .is_some_and(|range| range.starts_with("bytes=99-"))
    });
    Ok(())
}

#[laravel::test]
async fn a_gems_platform_builds_are_one_release(_app: Application) -> laravel::Result<()> {
    let body = "a 1.0 x\na 1.0-java x\na 1.0-x86_64-linux x\n";
    let _http = versions(body.len() as u64, 206, body);

    let pulled = pull_from(0, LIMITS).await?;

    assert_eq!(pulled.releases, [release("a", "1.0")]);
    assert_eq!(pulled.cursor, body.len().to_string());
    assert!(!pulled.gap);
    Ok(())
}

#[laravel::test]
async fn unchanged_etag_is_caught_up_without_a_get(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("rubygems.org/versions", 304);

    let pulled = Rubygems.pull(Some("500"), Some(ETAG), &LIMITS).await?;

    assert_eq!((pulled.cursor.as_str(), pulled.etag.as_deref()), ("500", Some(ETAG)));
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    http.assert_sent_count(1);
    http.assert_sent(|request| request.method() == "HEAD" && request.header("if-none-match") == Some(ETAG));
    Ok(())
}

#[laravel::test]
async fn a_cut_pull_resumes_after_its_last_line(_app: Application) -> laravel::Result<()> {
    let body = "a 1 x\nb 1 x\nc 1 x\n";
    let _http = versions(body.len() as u64, 206, body);

    let pulled = pull_from(
        0,
        Limits {
            max_events: 2,
            ..LIMITS
        },
    )
    .await?;

    assert_eq!(pulled.releases, [release("a", "1"), release("b", "1")]);
    assert_eq!(pulled.cursor, "12");
    assert!(!pulled.caught_up);
    assert_eq!(pulled.etag, None);
    Ok(())
}

#[laravel::test]
async fn an_answer_that_cannot_advance_the_offset_is_an_error(_app: Application) -> laravel::Result<()> {
    {
        // The whole file instead of the range asked for.
        let _http = versions(LENGTH, 200, TAIL);
        assert!(pull_from(OFFSET, LIMITS).await.is_err());
    }
    {
        let _http = versions(LENGTH, 206, "a 1.0");
        let error = pull_from(0, Limits { max_bytes: 5, ..LIMITS })
            .await
            .expect_err("a line over the cap");
        assert!(error.to_string().contains("5 bytes"), "{error}");
    }
    let _http = client::fake().with("rubygems.org/versions", 503);
    let error = pull_from(0, LIMITS).await.expect_err("503");
    assert!(error.to_string().contains("503"), "{error}");
    Ok(())
}
