mod support;

use std::time::{Duration, Instant};

use app::models::{Document, IndexRun, Library, LibraryKind, LibraryVersion, Snippet, VersionState};
use app::workflows::IndexLibraryVersion;
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::fake_embeddings;

const LLMS: &str = "# Docs Test\n\n> Docs Test is a library for testing crawlers.\n\n## Docs\n\n- [A](/a.md): the first page\n- [B](https://docs.test/b.md): another page\n- [C](/c.md#usage): a third page\n- [Again](/a.md#again)\n- [Self](/llms.txt)\n";
const A: &str = "# Alpha\n\nAlpha pages explain how the crawler reads linked Markdown files.\n";
const B: &str = "# Beta\n\nBeta pages explain how the crawler stops when a budget is spent.\n";
const C: &str = "# Gamma\n\nGamma pages explain how the crawler keeps requests apart in time.\n";

fn markdown(body: &str) -> FakeResponse {
    client::response()
        .header("content-type", "text/markdown; charset=utf-8")
        .body(body.to_owned())
}

/// `https://docs.test` serving `pages`, plus the embeddings server.
fn site(pages: &[(&str, FakeResponse)]) -> HttpFake {
    pages.iter().fold(fake_embeddings(), |http, (path, response)| {
        http.with(&format!("docs.test{path}"), response.clone())
    })
}

fn full_site() -> HttpFake {
    site(&[
        ("/llms.txt", markdown(LLMS)),
        ("/a.md", markdown(A)),
        ("/b.md", markdown(B)),
        ("/c.md", markdown(C)),
    ])
}

async fn llms_version(slug: &str, url: &str) -> laravel::Result<LibraryVersion> {
    let library = create!(Library {
        slug,
        kind: LibraryKind::Llmstxt,
        title: "llms",
        description: "",
        repo_url: url
    })
    .await?;
    create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await
}

async fn index(app: &Application, version: &LibraryVersion) {
    app.workflow(IndexLibraryVersion {
        library_version_id: version.id,
    })
    .await
    .assert_completed();
}

/// The indexed document paths, sorted, and the last run's warnings.
async fn crawl(app: &Application) -> laravel::Result<(Vec<String>, Vec<String>)> {
    let version = llms_version("/llmstxt/docs.test", "https://docs.test/llms.txt").await?;
    index(app, &version).await;
    Ok((paths().await?, warnings(version.id).await?))
}

async fn paths() -> laravel::Result<Vec<String>> {
    let mut paths: Vec<String> = Document::query()
        .get()
        .await?
        .into_iter()
        .map(|document| document.path)
        .collect();
    paths.sort();
    Ok(paths)
}

async fn warnings(version_id: u64) -> laravel::Result<Vec<String>> {
    let run = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version_id))
        .order_by(IndexRun::id.desc())
        .first_or_fail()
        .await?;
    Ok(serde_json::from_value(run.stats.expect("stats")["warnings"].clone())?)
}

#[laravel::test]
async fn indexes_llms_txt_and_its_same_host_pages(app: Application) -> laravel::Result<()> {
    let llms = "# Docs Test\n\n> Docs Test is a library for testing crawlers.\n\n- [A](/a.md): the first page\n- [B](/b.md): missing\n- [C](https://other.example/c.md)\n- [JS](javascript:alert(1))\n- [Mail](mailto:x@y)\n";
    let http = site(&[
        ("/llms.txt", markdown(llms)),
        ("/a.md", markdown(A)),
        ("/b.md", client::response().status(404)),
    ]);

    app.command("library:add --kind llmstxt https://docs.test/llms.txt --sync")
        .await
        .assert_successful();

    let version = LibraryVersion::query().first_or_fail().await?;
    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    app.assert_database_has("documents", json!({ "path": "docs.test/llms.txt", "kind": "llms" }))
        .await;
    app.assert_database_has("documents", json!({ "path": "docs.test/a.md", "kind": "md" }))
        .await;
    assert_eq!(paths().await?, ["docs.test/a.md", "docs.test/llms.txt"]);
    http.assert_not_sent(|request| request.url().contains("other.example"));

    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.title, "Docs Test");
    assert_eq!(library.description, "Docs Test is a library for testing crawlers.");
    assert_eq!(library.license, None);
    let warnings = warnings(version.id).await?;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("docs.test/b.md") && w.contains("404")),
        "{warnings:?}"
    );

    let alpha = Snippet::query()
        .get()
        .await?
        .into_iter()
        .find(|snippet| snippet.content.contains("Alpha pages"))
        .expect("alpha snippet");
    assert_eq!(alpha.source_url, "https://docs.test/a.md");

    let response = app
        .post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "query-docs",
                "arguments": { "libraryId": "/llmstxt/docs.test", "query": "how does the crawler read linked files" }
            }
        }))
        .await;
    response.assert_ok();
    let result: Value = response.json()["result"].clone();
    assert_eq!(result["isError"], false, "{result}");
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(text.contains("Alpha pages explain"), "{text}");
    Ok(())
}

fn capped(name: &str, value: &str) -> Application {
    app::testing::configure().with_env(name, value).create()
}

fn two_pages() -> Application {
    capped("INGEST_CRAWL_MAX_PAGES", "2")
}

/// Room for the llms.txt and `a.md`, not for `b.md`.
fn few_bytes() -> Application {
    capped("INGEST_MAX_TOTAL_BYTES", &(LLMS.len() + A.len() + 10).to_string())
}

fn no_time() -> Application {
    capped("INGEST_CRAWL_MAX_SECONDS", "0")
}

#[laravel::test(app = two_pages)]
async fn page_cap_stops_the_crawl_with_a_warning(app: Application) -> laravel::Result<()> {
    let _http = full_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["docs.test/a.md", "docs.test/llms.txt"]);
    assert!(
        warnings.iter().any(|w| w.contains("page limit reached")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test(app = few_bytes)]
async fn byte_cap_stops_the_crawl_with_a_warning(app: Application) -> laravel::Result<()> {
    let _http = full_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["docs.test/a.md", "docs.test/llms.txt"]);
    assert!(
        warnings.iter().any(|w| w.contains("size limit reached")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test(app = no_time)]
async fn time_cap_stops_the_crawl_with_a_warning(app: Application) -> laravel::Result<()> {
    let _http = full_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["docs.test/llms.txt"]);
    assert!(
        warnings.iter().any(|w| w.contains("time limit reached")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test]
async fn links_are_deduplicated_and_unlinked_pages_skipped(app: Application) -> laravel::Result<()> {
    let http = full_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(
        paths,
        [
            "docs.test/a.md",
            "docs.test/b.md",
            "docs.test/c.md",
            "docs.test/llms.txt"
        ]
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let sent = http.sent();
    let requests = |path: &str| sent.iter().filter(|request| request.url().ends_with(path)).count();
    assert_eq!((requests("/a.md"), requests("/llms.txt")), (1, 1));
    assert!(sent.iter().all(|request| !request.url().contains('#')));
    Ok(())
}

#[laravel::test]
async fn unsupported_content_types_are_one_warning(app: Application) -> laravel::Result<()> {
    let json = || client::response().header("content-type", "application/json").body("{}");
    let _http = site(&[
        ("/llms.txt", markdown(LLMS)),
        ("/a.md", json()),
        ("/b.md", json()),
        (
            "/c.md",
            client::response()
                .header("content-type", "text/html")
                .body(format!("<html><body><main>{C}</main></body></html>")),
        ),
    ]);
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["docs.test/c.md", "docs.test/llms.txt"]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains('2'), "{warnings:?}");
    app.assert_database_has("documents", json!({ "path": "docs.test/c.md", "kind": "html" }))
        .await;
    Ok(())
}

fn spaced() -> Application {
    capped("INGEST_CRAWL_DELAY_MS", "200")
}

#[laravel::test(app = spaced)]
async fn requests_are_spaced_by_the_crawl_delay(app: Application) -> laravel::Result<()> {
    let _http = full_site();
    let started = Instant::now();
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths.len(), 4);
    assert!(
        started.elapsed() >= Duration::from_millis(600),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[laravel::test]
async fn commit_sha_is_a_stable_content_digest(app: Application) -> laravel::Result<()> {
    let version = llms_version("/llmstxt/docs.test", "https://docs.test/llms.txt").await?;
    let mut shas = Vec::new();
    for a in [
        A,
        A,
        "# Alpha\n\nAlpha pages changed and the digest must change with them.\n",
    ] {
        let _http = site(&[
            ("/llms.txt", markdown(LLMS)),
            ("/a.md", markdown(a)),
            ("/b.md", markdown(B)),
            ("/c.md", markdown(C)),
        ]);
        index(&app, &version).await;
        shas.push(LibraryVersion::find_or_fail(version.id).await?.commit_sha.expect("sha"));
    }
    assert_eq!(shas[0].len(), 64);
    assert_eq!(shas[0], shas[1]);
    assert_ne!(shas[1], shas[2]);
    Ok(())
}

#[laravel::test]
async fn llms_full_txt_is_one_document(app: Application) -> laravel::Result<()> {
    let full = "# Docs Test\n\n> Everything in one file.\n\n## Install\n\nInstall the package with the package manager of your platform.\n\n```sh\nnpm install docs-test\n```\n";
    let _http = site(&[("/llms-full.txt", markdown(full))]);
    let version = llms_version("/llmstxt/docs.test", "https://docs.test/llms-full.txt").await?;
    index(&app, &version).await;
    assert_eq!(paths().await?, ["docs.test/llms-full.txt"]);
    assert!(Snippet::query().count().await? >= 2);
    Ok(())
}

fn remote_only() -> Application {
    capped("INGEST_ALLOW_LOCAL", "false")
}

#[laravel::test(app = remote_only)]
async fn ssrf_is_refused(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let local = llms_version("/llmstxt/127.0.0.1", "https://127.0.0.1/llms.txt").await?;
    app.workflow(IndexLibraryVersion {
        library_version_id: local.id,
    })
    .await
    .assert_failed();
    let error = LibraryVersion::find_or_fail(local.id).await?.error.expect("error");
    assert!(error.contains("private or local"), "{error}");
    http.assert_sent_count(0);
    drop(http);

    let llms = "# Public\n\n> A public llms.txt whose link redirects to the metadata service.\n\n- [Evil](/evil)\n\nThis index has enough prose of its own to be worth indexing.\n";
    let http = fake_embeddings()
        .with("93.184.216.34/llms.txt", markdown(llms))
        .with(
            "93.184.216.34/evil",
            client::response()
                .status(302)
                .header("location", "http://169.254.169.254/"),
        )
        .with("93.184.216.34/big.txt", markdown(&"x".repeat(50_000_000)));
    let public = llms_version("/llmstxt/93.184.216.34", "https://93.184.216.34/llms.txt").await?;
    index(&app, &public).await;
    let warnings = warnings(public.id).await?;
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("/evil") && w.contains("private or local")),
        "{warnings:?}"
    );
    http.assert_not_sent(|request| request.url().contains("169.254.169.254"));

    let big = llms_version("/llmstxt/big", "https://93.184.216.34/big.txt").await?;
    app.workflow(IndexLibraryVersion {
        library_version_id: big.id,
    })
    .await
    .assert_failed();
    let error = LibraryVersion::find_or_fail(big.id).await?.error.expect("error");
    assert!(error.contains("larger than"), "{error}");
    Ok(())
}

#[laravel::test]
async fn a_page_path_longer_than_the_column_is_cut(app: Application) -> laravel::Result<()> {
    let long = format!("/{}.md", "p".repeat(1100));
    let _http = site(&[
        ("/llms.txt", markdown(&format!("# Docs Test\n\n- [Long]({long})\n"))),
        (&long, markdown(A)),
    ]);
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(paths.iter().all(|path| path.len() <= 1024), "{paths:?}");
    Ok(())
}
