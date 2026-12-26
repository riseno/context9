mod support;

use std::time::{Duration, Instant};

use app::models::{Document, IndexRun, Library, LibraryKind, LibraryVersion, Snippet, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::model::create;
use laravel::testing::prelude::*;
use support::fake_embeddings;

const ROBOTS: &str = "User-agent: *\nDisallow: /docs/private\n";

fn html(title: &str, prose: &str, links: &[&str]) -> FakeResponse {
    let links: String = links
        .iter()
        .map(|href| format!("<a href=\"{href}\">link</a> "))
        .collect();
    client::response()
        .header("content-type", "text/html; charset=utf-8")
        .body(format!(
            "<html><head><title>{title}</title><meta name=\"description\" content=\"{title} docs\"></head><body><nav>{links}</nav><main><h1>{title}</h1><p>{prose}</p></main></body></html>"
        ))
}

fn start_page() -> FakeResponse {
    html(
        "Site Docs",
        "The site documentation explains how the crawler walks a website.",
        &[
            "/docs/a",
            "b",
            "/docs/private/c",
            "https://elsewhere.test/",
            "/docs/cal?month=3",
            "/blog/post",
            "/docs/logo.png",
            "mailto:docs@site.test",
        ],
    )
}

fn page_a() -> FakeResponse {
    html(
        "Alpha",
        "Alpha pages describe how links are followed breadth first.",
        &["/docs/", "/docs/b", "/docs/deep"],
    )
}

fn page_b() -> FakeResponse {
    html("Beta", "Beta pages describe how robots rules are honored.", &[])
}

/// `https://site.test` with `robots` and `pages`, plus the embeddings server.
fn site(robots: FakeResponse, pages: &[(&str, FakeResponse)]) -> HttpFake {
    pages.iter().fold(
        fake_embeddings().with("site.test/robots.txt", robots),
        |http, (path, response)| http.with(&format!("site.test{path}"), response.clone()),
    )
}

fn text(body: &str) -> FakeResponse {
    client::response()
        .header("content-type", "text/plain")
        .body(body.to_owned())
}

fn standard_site() -> HttpFake {
    site(
        text(ROBOTS),
        &[
            ("/docs/", start_page()),
            ("/docs/a", page_a()),
            ("/docs/b", page_b()),
            (
                "/docs/deep",
                html("Deep", "Deep pages sit two links away from the start page.", &[]),
            ),
        ],
    )
}

async fn website_version(url: &str) -> laravel::Result<LibraryVersion> {
    let library = create!(Library {
        slug: "/websites/site.test-docs",
        kind: LibraryKind::Website,
        title: "site.test",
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
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
}

async fn failure(app: &Application, version: &LibraryVersion) -> laravel::Result<String> {
    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();
    Ok(LibraryVersion::find_or_fail(version.id).await?.error.expect("error"))
}

/// Indexes `https://site.test/docs/` and returns the sorted document paths and the warnings.
async fn crawl(app: &Application) -> laravel::Result<(Vec<String>, Vec<String>)> {
    let version = website_version("https://site.test/docs/").await?;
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
async fn crawls_in_scope_pages_and_respects_robots(app: Application) -> laravel::Result<()> {
    let http = standard_site();

    app.command("library:add --kind website https://site.test/docs/ --sync")
        .await
        .assert_successful();

    let version = LibraryVersion::query().first_or_fail().await?;
    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_eq!(
        paths().await?,
        [
            "site.test/docs/",
            "site.test/docs/a",
            "site.test/docs/b",
            "site.test/docs/deep"
        ]
    );
    app.assert_database_has("documents", json!({ "path": "site.test/docs/a", "kind": "html" }))
        .await;
    for path in [
        "/docs/private/c",
        "elsewhere.test",
        "/docs/cal",
        "/blog/post",
        "/docs/logo.png",
        "mailto",
    ] {
        http.assert_not_sent(|request| request.url().contains(path));
    }
    let sent = http.sent();
    assert_eq!(
        sent.iter().filter(|request| request.url().ends_with("/docs/a")).count(),
        1
    );
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.title, "Site Docs");
    assert_eq!(library.description, "Site Docs docs");
    Ok(())
}

#[laravel::test]
async fn sitemap_seeds_pages(app: Application) -> laravel::Result<()> {
    let xml = |body: String| client::response().header("content-type", "application/xml").body(body);
    let http = site(
        text(
            "User-agent: *\nDisallow: /docs/private\nSitemap: https://site.test/index.xml\nSitemap: https://elsewhere.test/sitemap.xml\n",
        ),
        &[
            (
                "/docs/",
                html("Site Docs", "The start page links nowhere at all, on purpose.", &[]),
            ),
            (
                "/index.xml",
                xml("<sitemapindex><sitemap><loc>https://site.test/s1.xml</loc></sitemap></sitemapindex>".to_owned()),
            ),
            (
                "/s1.xml",
                xml(["/docs/hidden", "/docs/private/x", "/blog/y"]
                    .iter()
                    .map(|path| format!("<url><loc>https://site.test{path}</loc></url>"))
                    .chain(["<url><loc>https://elsewhere.test/docs/z</loc></url>".to_owned()])
                    .collect::<String>()),
            ),
            (
                "/docs/hidden",
                html("Hidden", "Hidden pages are only listed in the sitemap.", &[]),
            ),
        ],
    );
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/hidden"]);
    for path in ["elsewhere.test", "/docs/private/x", "/blog/y"] {
        http.assert_not_sent(|request| request.url().contains(path));
    }
    Ok(())
}

#[laravel::test]
async fn robots_404_allows_all_and_the_default_sitemap_is_read(app: Application) -> laravel::Result<()> {
    let _http = site(
        client::response().status(404),
        &[
            (
                "/docs/",
                html(
                    "Site Docs",
                    "The start page links to a page robots would block.",
                    &["/docs/private/c"],
                ),
            ),
            (
                "/docs/private/c",
                html("C", "Private pages are crawled when there is no robots.txt.", &[]),
            ),
            (
                "/sitemap.xml",
                client::response().body("<urlset><url><loc>https://site.test/docs/z</loc></url></urlset>"),
            ),
            (
                "/docs/z",
                html("Z", "Z pages come from the default sitemap location.", &[]),
            ),
        ],
    );
    let (paths, _) = crawl(&app).await?;
    assert_eq!(
        paths,
        ["site.test/docs/", "site.test/docs/private/c", "site.test/docs/z"]
    );
    Ok(())
}

/// Item 207: a crawl failed for good on one DNS error. A site that does not answer now may answer
/// on the step's next try; only once the tries are spent does the crawl give up.
#[laravel::test]
async fn an_unavailable_robots_txt_is_tried_again(app: Application) -> laravel::Result<()> {
    let http = site(client::response().status(503), &[("/docs/", start_page())]);
    let version = website_version("https://site.test/docs/").await?;
    let run = app.workflow(IndexLibraryVersion::new(version.id)).await;
    for _ in 0..2 {
        run.assert_retrying("fetch and parse");
        app.travel(2.minutes());
        run.advance().await;
    }
    run.assert_failed();
    assert_eq!(
        LibraryVersion::find_or_fail(version.id).await?.error.as_deref(),
        Some("robots.txt is unavailable; not crawling")
    );
    http.assert_not_sent(|request| request.url().ends_with("/docs/"));
    Ok(())
}

#[laravel::test]
async fn an_unavailable_start_page_is_tried_again(app: Application) -> laravel::Result<()> {
    let _http = site(text(ROBOTS), &[("/docs/", client::response().status(502))]);
    let version = website_version("https://site.test/docs/").await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_retrying("fetch and parse");
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn a_host_that_does_not_resolve_is_tried_again(app: Application) -> laravel::Result<()> {
    let _http = client::fake();
    let version = website_version("https://context9-test.invalid/docs/").await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_retrying("fetch and parse");
    Ok(())
}

#[laravel::test]
async fn a_start_page_robots_disallows_is_refused(app: Application) -> laravel::Result<()> {
    let _http = site(
        text("User-agent: context9bot\nDisallow: /\n"),
        &[("/docs/", start_page())],
    );
    let version = website_version("https://site.test/docs/").await?;
    assert!(failure(&app, &version).await?.contains("robots.txt"));
    Ok(())
}

fn capped(name: &str, value: &str) -> Application {
    app::testing::configure().with_env(name, value).create()
}

/// `/sitemap.xml`, the start page and one more.
fn three_requests() -> Application {
    capped("INGEST_CRAWL_MAX_PAGES", "3")
}

fn shallow() -> Application {
    capped("INGEST_CRAWL_MAX_DEPTH", "1")
}

fn no_time() -> Application {
    capped("INGEST_CRAWL_MAX_SECONDS", "0")
}

#[laravel::test(app = three_requests)]
async fn page_cap_warns_and_keeps_what_was_fetched(app: Application) -> laravel::Result<()> {
    let _http = standard_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/a"]);
    assert!(
        warnings.iter().any(|w| w.contains("page limit reached")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test(app = shallow)]
async fn depth_cap_warns_and_keeps_what_was_fetched(app: Application) -> laravel::Result<()> {
    let http = standard_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/a", "site.test/docs/b"]);
    assert!(
        warnings.iter().any(|w| w.contains("depth limit reached")),
        "{warnings:?}"
    );
    http.assert_not_sent(|request| request.url().ends_with("/docs/deep"));
    Ok(())
}

#[laravel::test(app = no_time)]
async fn time_cap_warns_and_keeps_what_was_fetched(app: Application) -> laravel::Result<()> {
    let _http = standard_site();
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/"]);
    assert!(
        warnings.iter().any(|w| w.contains("time limit reached")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test(app = no_time)]
async fn sitemaps_are_not_read_past_the_time_cap(app: Application) -> laravel::Result<()> {
    let http = site(
        text("User-agent: *\nSitemap: https://site.test/s.xml\n"),
        &[("/docs/", start_page())],
    );
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/"]);
    http.assert_not_sent(|request| request.url().ends_with("/s.xml"));
    Ok(())
}

#[laravel::test]
async fn redirect_off_origin_is_skipped(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[
            ("/docs/", start_page()),
            (
                "/docs/a",
                client::response()
                    .status(302)
                    .header("location", "https://elsewhere.test/a"),
            ),
            ("/docs/b", page_b()),
        ],
    )
    .with("elsewhere.test/a", page_a());
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/b"]);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("/docs/a") && w.contains("off the site")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test]
async fn non_html_is_skipped(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[
            ("/docs/", start_page()),
            (
                "/docs/a",
                client::response()
                    .header("content-type", "application/octet-stream")
                    .body("binary"),
            ),
            (
                "/docs/b",
                client::response()
                    .header("content-type", "text/markdown")
                    .body("# Beta\n\nBeta pages can be Markdown served as text/markdown.\n"),
            ),
        ],
    );
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/b"]);
    app.assert_database_has("documents", json!({ "path": "site.test/docs/b", "kind": "md" }))
        .await;
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with('1') && w.contains("neither HTML nor Markdown")),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test]
async fn robots_crawl_delay_spaces_requests(app: Application) -> laravel::Result<()> {
    let _http = site(
        text("User-agent: *\nCrawl-delay: 0.2\n"),
        &[("/docs/", start_page()), ("/docs/a", page_b()), ("/docs/b", page_b())],
    );
    let started = Instant::now();
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths.len(), 3);
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[laravel::test]
async fn commit_sha_digest_is_stable_across_runs(app: Application) -> laravel::Result<()> {
    let version = website_version("https://site.test/docs/").await?;
    let mut shas = Vec::new();
    for b in [
        page_b(),
        page_b(),
        html("Beta", "Beta pages changed, and so must the digest.", &[]),
    ] {
        let _http = site(
            text(ROBOTS),
            &[("/docs/", start_page()), ("/docs/a", page_a()), ("/docs/b", b)],
        );
        index(&app, &version).await;
        shas.push(LibraryVersion::find_or_fail(version.id).await?.commit_sha.expect("sha"));
    }
    assert_eq!(shas[0], shas[1]);
    assert_ne!(shas[1], shas[2]);
    Ok(())
}

#[laravel::test]
async fn query_context_answers_from_crawled_pages(app: Application) -> laravel::Result<()> {
    let _http = standard_site();
    crawl(&app).await?;
    let request = ContextRequest {
        library_id: "/websites/site.test-docs".parse().expect("id"),
        query: "robots rules".to_owned(),
        language: None,
        version: None,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await? else {
        panic!("not found");
    };
    let beta = answer
        .snippets
        .iter()
        .find(|snippet| snippet.content.contains("robots rules are honored"))
        .expect("beta snippet");
    assert_eq!(beta.source_url, "https://site.test/docs/b");
    Ok(())
}

fn remote_only() -> Application {
    capped("INGEST_ALLOW_LOCAL", "false")
}

/// The review's L7: a robots.txt that redirects to a private address is refused for good, like
/// any URL the crawl refuses, not tried again for hours.
#[laravel::test(app = remote_only)]
async fn a_robots_txt_redirected_to_a_private_address_is_refused(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "93.184.216.34/robots.txt",
            client::response()
                .status(302)
                .header("location", "https://10.0.0.5/robots.txt"),
        )
        .with("*", 404);
    let version = website_version("https://93.184.216.34/docs/").await?;

    let error = failure(&app, &version).await?;

    assert!(error.contains("private or local"), "{error}");
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn private_start_url_is_refused(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let version = website_version("https://10.0.0.5/").await?;
    let error = failure(&app, &version).await?;
    assert!(error.contains("private or local"), "{error}");
    http.assert_sent_count(0);
    drop(http);

    let http = fake_embeddings()
        .with("93.184.216.34/robots.txt", client::response().status(404))
        .with(
            "93.184.216.34/docs/",
            html(
                "Public",
                "A public start page that links to a private address.",
                &["https://10.0.0.5/x"],
            ),
        );
    let library = create!(Library {
        slug: "/websites/93.184.216.34-docs",
        kind: LibraryKind::Website,
        title: "public",
        description: "",
        repo_url: "https://93.184.216.34/docs/"
    })
    .await?;
    let public = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;
    index(&app, &public).await;
    http.assert_not_sent(|request| request.url().contains("10.0.0.5"));
    Ok(())
}

fn xml(body: String) -> FakeResponse {
    client::response().header("content-type", "application/xml").body(body)
}

fn urlset(paths: impl Iterator<Item = String>) -> FakeResponse {
    xml(paths
        .map(|path| format!("<url><loc>https://site.test{path}</loc></url>"))
        .collect())
}

fn quiet_start() -> FakeResponse {
    html("Site Docs", "The start page links nowhere at all, on purpose.", &[])
}

#[laravel::test]
async fn a_sitemap_listed_many_times_is_read_once_and_waits_its_turn(app: Application) -> laravel::Result<()> {
    let robots = format!(
        "User-agent: *\nCrawl-delay: 0.2\n{}",
        "Sitemap: https://site.test/s.xml\n".repeat(50)
    );
    let http = site(
        text(&robots),
        &[
            ("/docs/", quiet_start()),
            ("/s.xml", urlset(["/docs/hidden".to_owned()].into_iter())),
            (
                "/docs/hidden",
                html("Hidden", "Hidden pages are only listed in the sitemap.", &[]),
            ),
        ],
    );
    let started = Instant::now();
    let (paths, _) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/", "site.test/docs/hidden"]);
    let sent = http.sent();
    assert_eq!(
        sent.iter().filter(|request| request.url().ends_with("/s.xml")).count(),
        1
    );
    // The sitemap, the start page and the hidden page, each after the one before.
    assert!(
        started.elapsed() >= Duration::from_millis(400),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[laravel::test(app = three_requests)]
async fn sitemaps_stop_once_the_page_cap_is_queued(app: Application) -> laravel::Result<()> {
    let robots = "User-agent: *\nSitemap: https://site.test/s.xml\nSitemap: https://site.test/t.xml\n";
    let http = site(
        text(robots),
        &[
            ("/docs/", quiet_start()),
            ("/s.xml", urlset((0..1000).map(|index| format!("/docs/p{index}")))),
            ("/t.xml", urlset((0..1000).map(|index| format!("/docs/q{index}")))),
        ],
    );
    crawl(&app).await?;
    http.assert_not_sent(|request| request.url().ends_with("/t.xml"));
    Ok(())
}

#[laravel::test]
async fn a_robots_txt_of_wildcards_does_not_stall_the_crawl(app: Application) -> laravel::Result<()> {
    // Each rule scans the rest of the path once per `*`.
    let rule = format!("Disallow: {}b\n", "/*a".repeat(30));
    let links: Vec<String> = (0..4_000)
        .map(|index| format!("/docs/{}{index}", "a".repeat(150)))
        .collect();
    let links: Vec<&str> = links.iter().map(String::as_str).collect();
    let _http = site(
        text(&format!("User-agent: *\n{}", rule.repeat(9_000))),
        &[(
            "/docs/",
            html("Site Docs", "The start page links to four thousand pages.", &links),
        )],
    );
    let started = Instant::now();
    crawl(&app).await?;
    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    Ok(())
}

#[laravel::test]
async fn redirects_are_checked_against_the_scope_and_robots(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[
            ("/docs/", start_page()),
            ("/docs/a", client::response().status(302).header("location", "/admin/x")),
            (
                "/docs/b",
                client::response().status(302).header("location", "/docs/private/y"),
            ),
            ("/admin/x", page_a()),
            ("/docs/private/y", page_b()),
        ],
    );
    let (paths, warnings) = crawl(&app).await?;
    assert_eq!(paths, ["site.test/docs/"]);
    for path in ["/docs/a", "/docs/b"] {
        assert!(
            warnings.iter().any(|w| w.contains(path) && w.contains("redirected")),
            "{path}: {warnings:?}"
        );
    }
    Ok(())
}

#[laravel::test]
async fn content_types_are_read_in_any_case(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[
            ("/docs/", start_page()),
            (
                "/docs/b",
                client::response()
                    .header("content-type", "Text/HTML; Charset=UTF-8")
                    .body("<main><h1>Beta</h1><p>Beta pages are served with a capitalized type.</p></main>"),
            ),
        ],
    );
    let (paths, _) = crawl(&app).await?;
    assert!(paths.contains(&"site.test/docs/b".to_owned()), "{paths:?}");
    Ok(())
}

#[laravel::test]
async fn a_website_page_without_a_title_uses_its_url_path(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[
            (
                "/docs/",
                html(
                    "Site Docs",
                    "The start page links to a page with no title.",
                    &["getting-started"],
                ),
            ),
            (
                "/docs/getting-started",
                client::response()
                    .header("content-type", "text/html")
                    .body("<main><p>This page has no heading and no title element at all.</p></main>"),
            ),
        ],
    );
    crawl(&app).await?;

    let untitled = Snippet::query()
        .filter(Snippet::content.eq("This page has no heading and no title element at all."))
        .first_or_fail()
        .await?;
    assert_eq!(untitled.title, "Getting started");
    Ok(())
}
