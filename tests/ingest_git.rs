mod support;

use std::io::Read;
use std::net::TcpListener;

use app::config::ingest::Ingest;
use app::ingest::git::{self, Remote, SizePoll, Verdict};
use app::ingest::repo_config::{DocFilter, RepoConfig};
use app::ingest::{license, register, versions};
use app::models::{
    Document, IndexRun, Library, LibraryKind, LibraryOrigin, LibraryVersion, Snippet, VersionSource, VersionState,
};
use app::workflows::IndexLibraryVersion;
use laravel::model::create;
use laravel::testing::prelude::*;
use support::git::Repo;
use support::{MIT, fake_embeddings, noise};

fn repo() -> Repo {
    Repo::new(&[
        ("README.md", "# Demo\n\nA demo repository."),
        ("docs/a.md", "# A\n\nSome docs."),
        ("docs/big.md", &"x".repeat(2000)),
        ("docs/notes.txt", "not markdown"),
        ("node_modules/x.md", "# Vendored"),
        ("LICENSE", MIT),
    ])
}

#[laravel::test]
async fn the_tag_list_is_read_up_to_its_byte_cap(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let head = repo.head();
    // More than the cap of names git takes and `is_ref_name` refuses (`+`), sorted before `v1.0.0`.
    let junk = format!("a+{}", "a".repeat(150));
    let mut refs: String = (0..git::MAX_TAG_LIST_BYTES / junk.len() + 100)
        .map(|index| format!("{head} refs/tags/{junk}{index:06}\n"))
        .collect();
    refs.push_str(&format!("{head} refs/tags/v1.0.0\n"));
    std::fs::write(repo.path.join("packed-refs"), refs)?;

    let tags = git::list_tags(&repo.url()).await?;

    assert!(tags.is_empty(), "git was stopped before `v1.0.0`: {tags:?}");
    Ok(())
}

#[test]
fn pinning_needs_git_2_37() {
    for old in ["git version 2.34.1", "git version 2.36.6", "not git", ""] {
        assert!(!git::pins_addresses(old), "{old}");
    }
    for new in [
        "git version 2.37.0",
        "git version 2.50.1 (Apple Git-155)\n",
        "git version 3.0.0",
    ] {
        assert!(git::pins_addresses(new), "{new}");
    }
}

fn default_work_dir() -> Application {
    app::testing::configure()
        .with_env("APP_BASE_PATH", ".")
        .with_env("INGEST_WORK_DIR", "storage/app/ingest")
        .create()
}

/// Git reads a relative path given after `-C` from that directory, as the checkout's path list.
#[laravel::test(app = default_work_dir)]
fn the_default_work_dir_is_made_absolute(_app: Application) {
    let dir = git::work_dir(&Ingest::current());

    assert!(dir.is_absolute(), "{}", dir.display());
    assert!(dir.ends_with("storage/app/ingest"));
}

fn small_caps() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_FILE_BYTES", "1000")
        .create()
}

fn one_file_cap() -> Application {
    app::testing::configure().with_env("INGEST_MAX_FILES", "1").create()
}

fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

fn small_transfer_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_CLONE_BYTES", "100000")
        .with_env("INGEST_WORK_DIR", scratch_dir().to_string_lossy())
        .create()
}

fn scratch_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("context9-transfer-cap")
}

fn small_checkout_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_CLONE_BYTES", "100000")
        .with_env("INGEST_WORK_DIR", checkout_scratch_dir().to_string_lossy())
        .create()
}

fn checkout_scratch_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("context9-checkout-cap")
}

/// What a failed clone left in `dir`, the shared `home` aside.
fn leftovers(dir: &std::path::Path) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "home")
        .collect()
}

fn one_second_timeout() -> Application {
    app::testing::configure()
        .with_env("INGEST_CLONE_TIMEOUT_SECONDS", "1")
        .create()
}

#[laravel::test]
async fn clone_returns_sha_and_removes_dir_on_drop(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let checkout = git::clone_shallow(&repo.url(), None).await?;
    let dir = checkout.dir.clone();

    assert_eq!(checkout.commit_sha, repo.head());
    assert_eq!(checkout.ref_name, "main");
    assert!(dir.join("README.md").exists());
    assert!(!dir.join(".git/hooks").exists(), "the checkout must not install hooks");

    drop(checkout);
    assert!(!dir.exists());
    Ok(())
}

#[laravel::test(app = small_caps)]
async fn doc_files_filters_and_sorts(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let checkout = git::clone_shallow(&repo.url(), None).await?;

    let files = git::doc_files(&checkout, &DocFilter::new(&RepoConfig::default()).0, &Ingest::current())?;
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["README.md", "docs/a.md"]);
    assert_eq!(files[1].bytes, 15);
    Ok(())
}

#[laravel::test(app = small_caps)]
async fn clone_fetches_and_checks_out_only_doc_files_within_the_cap(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let checkout = git::clone_shallow(&repo.url(), None).await?;

    assert!(checkout.dir.join("docs/a.md").exists());
    assert!(!checkout.dir.join("docs/notes.txt").exists());
    assert!(!checkout.dir.join("docs/big.md").exists());
    let objects = support::isolated::command("git")
        .args(["rev-list", "--objects", "--missing=print", "HEAD"])
        .current_dir(&checkout.dir)
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()?;
    let missing = String::from_utf8_lossy(&objects.stdout)
        .lines()
        .filter(|line| line.starts_with('?'))
        .count();
    assert_eq!(missing, 1, "only docs/big.md's blob is over the cap");
    Ok(())
}

#[laravel::test]
async fn symlinks_are_not_checked_out(_app: Application) -> laravel::Result<()> {
    let repo = Repo::with_symlinks(
        &[("README.md", "# Demo\n\nA demo repository.")],
        &[("LICENSE", "/dev/zero"), ("docs.md", "/etc/passwd")],
    );
    let checkout = git::clone_shallow(&repo.url(), None).await?;

    for link in ["LICENSE", "docs.md"] {
        assert!(!checkout.dir.join(link).is_symlink(), "{link}");
    }
    assert_eq!(license::detect(&checkout.dir), None);
    let paths: Vec<String> = git::doc_files(&checkout, &DocFilter::new(&RepoConfig::default()).0, &Ingest::current())?
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["README.md"]);
    Ok(())
}

#[laravel::test(app = one_file_cap)]
async fn doc_files_enforces_the_file_cap(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let checkout = git::clone_shallow(&repo.url(), None).await?;

    let error = git::doc_files(&checkout, &DocFilter::new(&RepoConfig::default()).0, &Ingest::current())
        .expect_err("too many files");
    assert_eq!(error.to_string(), "over the limit of 1 documentation files");
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn https_only_unless_local_allowed(_app: Application) {
    let repo = repo();
    for url in [
        repo.url(),
        "http://example.com/acme/docs.git".to_owned(),
        "--upload-pack=touch".to_owned(),
    ] {
        let error = git::clone_shallow(&url, None).await.expect_err("rejected");
        assert!(error.to_string().contains("https://"), "{error}");
        assert!(git::resolve_ref(&url, None).await.is_err());
    }
}

#[laravel::test(app = remote_only)]
async fn private_hosts_are_rejected(_app: Application) {
    for host in [
        "127.0.0.1",
        "localhost",
        "10.1.2.3",
        "169.254.169.254",
        "[::1]",
        "[fe80::1]",
        "[::ffff:192.168.0.1]",
    ] {
        let url = format!("https://{host}/acme/docs.git");
        let error = git::clone_shallow(&url, None).await.expect_err(&url);
        assert!(error.to_string().contains("private or local address"), "{url}: {error}");
        assert!(git::resolve_ref(&url, None).await.is_err());
    }
}

#[laravel::test(app = one_second_timeout)]
async fn clone_times_out_and_errors_cleanly(_app: Application) {
    // Accepts the connection and never answers the TLS handshake.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 1024]);
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
    });

    let error = git::clone_shallow(&format!("https://127.0.0.1:{port}/acme/docs.git"), None)
        .await
        .expect_err("timed out");
    assert!(error.to_string().contains("timeout"), "{error}");
}

/// Found on a running stack: a failed `ls-tree -z` put its NUL-separated output in the step's
/// error, which Postgres refused, so the run was never recorded and was tried again and again.
#[laravel::test]
async fn a_failed_command_leaves_no_nul_in_its_error(_app: Application) -> laravel::Result<()> {
    let failed = laravel::process::run(["sh", "-c", "printf 'a\\0b'; exit 3"])
        .await?
        .ensure_successful()
        .expect_err("exit code 3");

    let message = git::failure(failed).to_string();

    assert!(!message.contains('\0'), "{message:?}");
    assert!(message.contains("exit code 3"), "{message}");
    Ok(())
}

#[laravel::test]
async fn resolve_ref_matches_clone_sha(_app: Application) -> laravel::Result<()> {
    let repo = repo();

    let (sha, ref_name) = git::resolve_ref(&repo.url(), None).await?;
    assert_eq!(sha, repo.head());
    assert_eq!(ref_name, "main");

    let (sha, _) = git::resolve_ref(&repo.url(), Some("main")).await?;
    assert_eq!(sha, git::clone_shallow(&repo.url(), Some("main")).await?.commit_sha);
    Ok(())
}

#[laravel::test]
fn license_detects_mit_and_returns_none_for_unknown() {
    let dir = std::env::temp_dir()
        .join("context9-license")
        .join(laravel::str::ulid().to_string());
    std::fs::create_dir_all(&dir).unwrap();

    assert_eq!(license::detect(&dir), None);
    std::fs::write(dir.join("LICENSE.md"), MIT).unwrap();
    assert_eq!(license::detect(&dir).as_deref(), Some("MIT"));
    std::fs::write(dir.join("LICENSE.md"), "All rights reserved.").unwrap();
    assert_eq!(license::detect(&dir), None);
    // Only the head of the file is read.
    std::fs::write(dir.join("LICENSE.md"), format!("{}\n{MIT}", " ".repeat(100_000))).unwrap();
    assert_eq!(license::detect(&dir), None);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[laravel::test(app = small_transfer_cap)]
async fn clone_over_the_transfer_cap_errors_and_cleans_up(_app: Application) {
    // Three different 400 KB blobs, each under the blob cap, so git can't delta them away.
    let text = noise(1_200_000);
    let (a, rest) = text.split_at(400_000);
    let (b, c) = rest.split_at(400_000);
    let repo = Repo::new(&[("docs/a.md", a), ("docs/b.md", b), ("docs/c.md", c)]);

    let error = git::clone_shallow(&repo.url(), None).await.expect_err("over the cap");
    assert!(error.to_string().contains("exceeds"), "{error}");
    let left = leftovers(&scratch_dir());
    assert!(left.is_empty(), "{left:?}");
}

#[laravel::test(app = small_checkout_cap)]
async fn checkout_over_the_clone_cap_errors_before_writing(_app: Application) {
    // One 50 KB blob that 100 tree entries name: a tiny transfer, a 5 MB checkout.
    let zeros = "0".repeat(50_000);
    let paths: Vec<String> = (0..100).map(|index| format!("docs/{index}.md")).collect();
    let files: Vec<(&str, &str)> = paths.iter().map(|path| (path.as_str(), zeros.as_str())).collect();
    let repo = Repo::new(&files);

    let error = git::clone_shallow(&repo.url(), None).await.expect_err("over the cap");
    assert!(error.to_string().contains("checkout exceeds 100000 bytes"), "{error}");
    let left = leftovers(&checkout_scratch_dir());
    assert!(left.is_empty(), "{left:?}");
}

#[laravel::test]
async fn git_connects_to_the_host_that_was_checked(_app: Application) {
    // Each records whether git connected to it, then hangs up.
    let listen = || {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let connected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = connected.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                drop(stream);
            }
        });
        (port, connected)
    };
    let ((checked, checked_hit), (other, other_hit)) = (listen(), listen());

    // The checked parse ends the host at the `\`; curl ends the user info at `\@`.
    let url = format!("https://127.0.0.1:{checked}\\@127.0.0.1:{other}/owner/name");
    assert!(git::clone_shallow(&url, None).await.is_err());
    assert!(checked_hit.load(std::sync::atomic::Ordering::SeqCst));
    assert!(!other_hit.load(std::sync::atomic::Ordering::SeqCst));
}

/// Accepts connections on a loopback port and counts them, hanging up at once.
fn counting_listener() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = accepted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(stream);
        }
    });
    (port, accepted)
}

#[laravel::test]
async fn git_connects_to_the_pinned_address_not_a_fresh_lookup(_app: Application) {
    let version = support::isolated::command("git")
        .arg("--version")
        .output()
        .expect("git");
    let version = String::from_utf8_lossy(&version.stdout).into_owned();
    let (major, minor) = version
        .split_whitespace()
        .nth(2)
        .and_then(|number| {
            let mut parts = number.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
            Some((parts.next()?, parts.next()?))
        })
        .expect("a git version");
    assert!(
        (major, minor) >= (2, 37),
        "http.curloptResolve needs git 2.37 or newer, found {version}"
    );

    let (port, accepted) = counting_listener();
    let url = format!("https://pinned.invalid:{port}/o/n");
    let pinned = Remote {
        url: url.clone(),
        pin: Some(format!("pinned.invalid:{port}:127.0.0.1")),
    };
    let config = Ingest::current();
    assert!(
        git::run_git_remote(&config, &pinned, vec!["ls-remote", "--", &url])
            .await
            .is_err()
    );
    assert!(
        accepted.load(std::sync::atomic::Ordering::SeqCst) >= 1,
        "git used the pin"
    );

    let before = accepted.load(std::sync::atomic::Ordering::SeqCst);
    let unpinned = Remote {
        url: url.clone(),
        pin: None,
    };
    let error = git::run_git_remote(&config, &unpinned, vec!["ls-remote", "--", &url])
        .await
        .expect_err("pinned.invalid does not resolve");
    assert!(error.to_string().contains("resolve"), "{error}");
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), before);
}

/// The bare IPv6 form was checked once against git 2.50.1 and libcurl 8.7.1: git connected to
/// `::1` with `http.curloptResolve=pinned.invalid:{port}:::1`, as it did with `[::1]` and with a
/// mixed list `::1,127.0.0.1` when only the IPv4 address listened.
#[test]
fn pin_covers_every_checked_address_and_the_port() {
    let addresses: Vec<std::net::SocketAddr> = vec![
        "93.184.216.34:443".parse().unwrap(),
        "[2606:2800:220:1::1]:443".parse().unwrap(),
    ];
    let url = "https://example.test/o/n".parse().unwrap();
    assert_eq!(
        git::pin_for(&url, &addresses),
        "example.test:443:93.184.216.34,2606:2800:220:1::1"
    );
    let url = "https://example.test:8443/o/n".parse().unwrap();
    assert_eq!(
        git::pin_for(&url, &addresses),
        "example.test:8443:93.184.216.34,2606:2800:220:1::1"
    );
}

#[test]
fn size_poll_keeps_the_last_good_size_when_a_measurement_fails() {
    let mut poll = SizePoll::default();
    assert_eq!(poll.observe(Some(50), 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(Some(150), 100), Verdict::Exceeded);

    let mut poll = SizePoll::default();
    assert_eq!(poll.observe(Some(150), 100), Verdict::Exceeded);
    assert_eq!(
        poll.observe(None, 100),
        Verdict::Exceeded,
        "a failure does not reset the size to 0"
    );
}

#[test]
fn size_poll_gives_up_after_three_failures_in_a_row() {
    let mut poll = SizePoll::default();
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::GiveUp);
}

#[test]
fn size_poll_resets_the_failure_count_on_a_good_measurement() {
    let mut poll = SizePoll::default();
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(Some(10), 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::Within);
    assert_eq!(poll.observe(None, 100), Verdict::GiveUp);
}

#[laravel::test]
async fn a_snippet_without_a_heading_takes_a_title(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let code = "Run the command below to try it in your own project.\n\n```sh\ncargo add demo\n```\n";
    let repo = Repo::new(&[
        ("README.md", code),
        ("serde/README.md", code),
        ("docs/getting-started.md", code),
        ("docs/guide.md", &format!("---\ntitle: The guide\n---\n{code}")),
        ("LICENSE", MIT),
    ]);
    let library = create!(Library {
        slug: "/acme/demo",
        title: "Demo",
        description: "",
        repo_url: repo.url()
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let snippets = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    for (path, title) in [
        ("/README.md", "Demo"),
        ("/serde/README.md", "Serde"),
        ("/docs/getting-started.md", "Getting started"),
        ("/docs/guide.md", "The guide"),
    ] {
        let of_file: Vec<&str> = snippets
            .iter()
            .filter(|snippet| snippet.source_url.ends_with(&format!("{}{path}", repo.head())))
            .map(|snippet| snippet.title.as_str())
            .collect();
        assert!(!of_file.is_empty(), "{path}");
        assert!(of_file.iter().all(|found| *found == title), "{path}: {of_file:?}");
    }
    let untitled = Snippet::query().filter(Snippet::title.eq("")).count().await?;
    assert_eq!(untitled, 0);
    Ok(())
}

/// An operator's (or an on-demand) library of a repository with `docs-v3` beside `docs`, after
/// its default run and the runs that one starts.
async fn index_versioned(app: &Application, origin: LibraryOrigin) -> laravel::Result<(Library, LibraryVersion)> {
    let repo = Repo::new(&[
        (
            "docs/guide.md",
            "# Guide\n\nThe current guide says routes are declared with attributes.",
        ),
        (
            "docs-v3/guide.md",
            "# Guide\n\nThe version three guide says routes are declared in a routes file.",
        ),
        ("LICENSE", MIT),
    ]);
    let mut registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    laravel::model::update!(registered.library { origin }).await?;
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    Ok((registered.library, registered.version))
}

/// The paths of the version's snippets.
async fn snippet_paths(version_id: u64) -> laravel::Result<Vec<String>> {
    let mut paths = Vec::new();
    for snippet in Snippet::query()
        .filter(Snippet::library_version_id.eq(version_id))
        .get()
        .await?
    {
        paths.push(Document::find_or_fail(snippet.document_id).await?.path);
    }
    paths.sort();
    Ok(paths)
}

async fn versions_besides(library: &Library) -> laravel::Result<Vec<LibraryVersion>> {
    LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(false))
        .get()
        .await
}

async fn warnings_of(version_id: u64) -> laravel::Result<String> {
    let run = IndexRun::first_where(IndexRun::library_version_id.eq(version_id)).await?;
    Ok(run.expect("run").stats.expect("stats")["warnings"].to_string())
}

#[laravel::test]
async fn the_default_version_leaves_docs_v3_out(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let (_, latest) = index_versioned(&app, LibraryOrigin::Operator).await?;

    assert_eq!(snippet_paths(latest.id).await?, ["docs/guide.md"]);
    let warnings = warnings_of(latest.id).await?;
    assert!(
        warnings.contains("left out of the default version: docs-v3"),
        "{warnings}"
    );
    Ok(())
}

#[laravel::test]
async fn docs_v3_is_indexed_as_version_v3(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let (library, latest) = index_versioned(&app, LibraryOrigin::Operator).await?;

    let [v3] = &versions_besides(&library).await?[..] else {
        panic!("one folder version");
    };
    assert_eq!(v3.label, "v3");
    assert_eq!(v3.source, VersionSource::Folder);
    assert_eq!(v3.docs_folder.as_deref(), Some("docs-v3"));
    assert_eq!(v3.git_ref, latest.git_ref);
    assert_eq!(v3.state, VersionState::Finalized);
    assert_eq!(snippet_paths(v3.id).await?, ["docs-v3/guide.md"]);

    // The folder is gone from the next checkout: so is its version.
    versions::sync_folders(&library, &[]).await?;
    assert!(versions_besides(&library).await?.is_empty());
    Ok(())
}

#[laravel::test]
async fn an_on_demand_library_adds_no_folder_version_but_still_leaves_it_out(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let (library, latest) = index_versioned(&app, LibraryOrigin::OnDemand).await?;

    assert!(versions_besides(&library).await?.is_empty());
    assert_eq!(snippet_paths(latest.id).await?, ["docs/guide.md"]);
    let warnings = warnings_of(latest.id).await?;
    assert!(
        warnings.contains("left out of the default version: docs-v3;"),
        "{warnings}"
    );
    Ok(())
}

fn no_versioned_folders() -> Application {
    app::testing::configure()
        .with_env("INGEST_VERSIONED_FOLDERS", "false")
        .create()
}

#[laravel::test(app = no_versioned_folders)]
async fn the_switch_keeps_every_folder_in_the_default_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let (library, latest) = index_versioned(&app, LibraryOrigin::Operator).await?;

    assert!(versions_besides(&library).await?.is_empty());
    assert_eq!(snippet_paths(latest.id).await?, ["docs-v3/guide.md", "docs/guide.md"]);
    Ok(())
}
