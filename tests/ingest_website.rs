mod support;

use std::time::{Duration, Instant};

use app::config::ingest::Ingest;
use app::ingest::register;
use app::ingest::repo_config::RepoConfig;
use app::ingest::source::{DocFile, docs_site};
use app::models::{Document, IndexRun, Library, LibraryKind, LibraryOrigin, LibraryVersion, Snippet, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use support::git::Repo;
use support::{MIT, fake_embeddings};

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

// A docs site supplements a repository whose own docs are thin.

fn thin_repo() -> Repo {
    Repo::new(&[
        (
            "README.md",
            "# Demo\n\nA demo repository, as this sentence of the documentation explains at length.",
        ),
        (
            "docs/a.md",
            "# Install\n\nInstall the demo with its installer, as this sentence of the documentation explains at length.",
        ),
        (
            "docs/b.md",
            "# Use\n\nUse the demo by running it, as this sentence of the documentation explains at length.",
        ),
        (
            "docs/c.md",
            "# Upgrade\n\nUpgrade the demo with care, as this sentence of the documentation explains at length.",
        ),
        ("LICENSE", MIT),
    ])
}

/// Five pages under `https://site.test/`, the start page linking the other four.
fn five_pages() -> HttpFake {
    let pages = ["/a", "/b", "/c", "/d"];
    let page = |name: &str| {
        html(
            name,
            &format!("The {name} page explains how the {name} feature of the project works."),
            &[],
        )
    };
    site(
        text(ROBOTS),
        &[
            ("/a", page("A")),
            ("/b", page("B")),
            ("/c", page("C")),
            ("/d", page("D")),
        ],
    )
    .with("site.test/sitemap.xml", client::response().status(404))
    .with(
        "site.test/",
        html("Home", "The home page introduces the whole project.", &pages),
    )
}

/// Indexes `repo` as a library of `origin` whose `docs_url` is `https://site.test/`, and returns
/// the version's run.
async fn index_repo(app: &Application, repo: &Repo, origin: LibraryOrigin) -> laravel::Result<LibraryVersion> {
    let mut registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    update!(registered.library {
        origin,
        docs_url: Some("https://site.test/".to_owned())
    })
    .await?;
    app.workflow(IndexLibraryVersion::new(registered.version.id)).await;
    LibraryVersion::find_or_fail(registered.version.id).await
}

async fn site_paths() -> laravel::Result<Vec<String>> {
    Ok(paths()
        .await?
        .into_iter()
        .filter(|path| path.starts_with("site/"))
        .collect())
}

fn assert_not_requested(http: &HttpFake) {
    http.assert_not_sent(|request| request.url().contains("site.test"));
}

#[laravel::test]
async fn a_thin_repo_gets_its_site(app: Application) -> laravel::Result<()> {
    let _http = five_pages();
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_eq!(
        site_paths().await?,
        [
            "site/a.html",
            "site/b.html",
            "site/c.html",
            "site/d.html",
            "site/index.html"
        ]
    );
    assert_eq!(paths().await?.len(), 9, "the git docs stand beside them");
    for document in Document::query().get().await? {
        let Some(page) = document.path.strip_prefix("site/") else {
            continue;
        };
        let page = page.trim_end_matches(".html").replace("index", "");
        let snippets = Snippet::query()
            .filter(Snippet::document_id.eq(document.id))
            .get()
            .await?;
        assert!(!snippets.is_empty(), "{}", document.path);
        for snippet in snippets {
            assert_eq!(snippet.source_url, format!("https://site.test/{page}"));
        }
    }
    Ok(())
}

#[laravel::test]
async fn a_repo_with_enough_docs_is_left_alone(app: Application) -> laravel::Result<()> {
    let http = five_pages();
    let body = format!("# Guide\n\n{}", "Plenty of documentation here. ".repeat(300));
    let names: Vec<String> = (0..8).map(|index| format!("docs/{index}.md")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), body.as_str())).collect();
    let repo = Repo::new(&files);

    index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_not_requested(&http);
    assert_eq!(site_paths().await?, [""; 0]);
    Ok(())
}

#[laravel::test]
async fn an_on_demand_library_never_crawls_a_site(app: Application) -> laravel::Result<()> {
    let http = five_pages();
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::OnDemand).await?;

    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_not_requested(&http);
    Ok(())
}

fn no_site_pages() -> Application {
    capped("DOCS_SITE_MAX_PAGES", "0")
}

#[laravel::test(app = no_site_pages)]
async fn a_page_budget_of_zero_crawls_no_site(app: Application) -> laravel::Result<()> {
    let http = five_pages();
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_not_requested(&http);
    assert_eq!(paths().await?.len(), 4);
    Ok(())
}

const LICENCE: &str = "site footer says MIT, https://site.test/, 2026-12-27";

async fn enable(app: &Application, slug: &str) {
    app.command(&format!("library:docs-site {slug} --enable --licence '{LICENCE}'"))
        .await
        .assert_successful();
}

#[laravel::test(app = no_site_pages)]
async fn only_the_switched_on_library_crawls_its_site(app: Application) -> laravel::Result<()> {
    let http = five_pages().with("other.test*", client::response().status(503));
    let repo = thin_repo();
    index_repo(&app, &repo, LibraryOrigin::Operator).await?;
    let other_repo = thin_repo();
    let mut other = register::register(LibraryKind::Git, "acme/other", None, Some(&other_repo.url()))
        .await
        .expect("registered");
    update!(other.library {
        docs_url: Some("https://other.test/".to_owned())
    })
    .await?;
    assert_not_requested(&http);

    enable(&app, "/acme/demo").await;
    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();
    app.workflow(IndexLibraryVersion::new(other.version.id))
        .await
        .assert_completed();

    assert_eq!(site_paths().await?.len(), 5);
    http.assert_not_sent(|request| request.url().contains("other.test"));

    app.command("library:refresh /acme/demo --force")
        .await
        .assert_successful();
    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();
    let library = Library::query()
        .filter(Library::slug.eq("/acme/demo"))
        .first_or_fail()
        .await?;
    assert!(library.docs_site_enabled);
    assert_eq!(library.docs_site_licence.as_deref(), Some(LICENCE));
    assert_eq!(site_paths().await?.len(), 5);

    app.command("library:docs-site /acme/demo --disable")
        .await
        .assert_successful();
    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();
    assert_eq!(site_paths().await?, [""; 0]);
    Ok(())
}

/// The licence was checked for the library's `docs_url`, not for whatever its config names later.
#[laravel::test(app = no_site_pages)]
async fn a_switched_on_library_crawls_only_the_checked_site(app: Application) -> laravel::Result<()> {
    let http = five_pages().with("moved.test*", client::response().status(503));
    let repo = thin_repo();
    repo.advance(&[("context9.json", r#"{"docsUrl": "https://moved.test/"}"#)]);
    index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    enable(&app, "/acme/demo").await;
    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();

    assert_eq!(site_paths().await?.len(), 5);
    http.assert_not_sent(|request| request.url().contains("moved.test"));
    Ok(())
}

fn three_library_pages() -> Application {
    app::testing::configure()
        .with_env("DOCS_SITE_MAX_PAGES", "0")
        .with_env("DOCS_SITE_LIBRARY_PAGES", "3")
        .create()
}

#[laravel::test(app = three_library_pages)]
async fn the_switch_has_its_own_page_budget(app: Application) -> laravel::Result<()> {
    let _http = five_pages();
    let repo = thin_repo();
    index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    enable(&app, "/acme/demo").await;
    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();

    assert_eq!(site_paths().await?.len(), 3);
    Ok(())
}

/// A first run that took no site (here: on demand, as with `DOCS_SITE_MAX_PAGES=0`) does not
/// keep a later `library:reindex` of the same commit from taking it.
#[laravel::test]
async fn a_reindex_of_the_same_commit_adds_the_site(app: Application) -> laravel::Result<()> {
    let _http = five_pages();
    let repo = thin_repo();
    index_repo(&app, &repo, LibraryOrigin::OnDemand).await?;
    assert_eq!(site_paths().await?, [""; 0]);
    let mut library = Library::query().first_or_fail().await?;
    update!(library {
        origin: LibraryOrigin::Operator
    })
    .await?;

    app.command("library:reindex /acme/demo --sync")
        .await
        .assert_successful();

    assert_eq!(site_paths().await?.len(), 5);
    Ok(())
}

/// The git docs are indexed, no page of the site is, and the run says why.
async fn only_git_docs_and_a_warning(version: &LibraryVersion, about: &str) -> laravel::Result<()> {
    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_eq!(site_paths().await?, [""; 0]);
    assert_eq!(paths().await?.len(), 4);
    let warnings = warnings(version.id).await?;
    assert!(
        warnings.iter().any(|w| w.contains("site.test") && w.contains(about)),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test]
async fn robots_txt_disallow_means_no_pages_and_a_warning(app: Application) -> laravel::Result<()> {
    let http = site(text("User-agent: *\nDisallow: /\n"), &[]);
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    http.assert_not_sent(|request| request.url().ends_with("site.test/"));
    only_git_docs_and_a_warning(&version, "robots.txt").await
}

#[laravel::test]
async fn a_dead_site_is_a_warning_and_the_git_docs_stand(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings().with("site.test*", client::response().status(503));
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    only_git_docs_and_a_warning(&version, "was not indexed").await
}

#[laravel::test]
async fn a_site_of_404s_is_a_warning(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings().with("site.test*", client::response().status(404));
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    only_git_docs_and_a_warning(&version, "404").await
}

#[laravel::test]
async fn a_page_redirected_off_the_host_is_not_indexed(app: Application) -> laravel::Result<()> {
    let _http = site(
        text(ROBOTS),
        &[(
            "/a",
            client::response()
                .status(302)
                .header("location", "https://elsewhere.test/a"),
        )],
    )
    .with("elsewhere.test/a", page_a())
    .with("site.test/sitemap.xml", client::response().status(404))
    .with(
        "site.test/",
        html("Home", "The home page introduces the whole project.", &["/a"]),
    );
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(site_paths().await?, ["site/index.html"]);
    assert!(warnings(version.id).await?.iter().any(|w| w.contains("off the site")));
    Ok(())
}

/// The run ends on what the config says, without a request to the site.
async fn no_crawl_for(app: &Application, config: &str) -> laravel::Result<()> {
    let http = five_pages();
    let repo = thin_repo();
    repo.advance(&[("context9.json", config)]);

    let version = index_repo(app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(version.state, VersionState::Error);
    assert_not_requested(&http);
    Ok(())
}

#[laravel::test]
async fn a_disallowed_repo_is_not_crawled(app: Application) -> laravel::Result<()> {
    no_crawl_for(&app, r#"{"disallow": true}"#).await
}

#[laravel::test]
async fn a_redirected_repo_is_not_crawled(app: Application) -> laravel::Result<()> {
    no_crawl_for(&app, r#"{"redirect": "/acme/other"}"#).await
}

/// The git docs' four snippets and two of the site's.
fn six_snippets() -> Application {
    capped("INGEST_MAX_LIBRARY_SNIPPETS", "6")
}

#[laravel::test(app = six_snippets)]
async fn site_pages_past_the_snippet_cap_are_left_out(app: Application) -> laravel::Result<()> {
    let _http = five_pages();
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_eq!(site_paths().await?, ["site/a.html", "site/index.html"]);
    assert_eq!(paths().await?.len(), 6, "the git docs are all there");
    let warnings = warnings(version.id).await?;
    assert!(
        warnings.iter().any(|w| w.contains("6 snippets") && w.contains("site")),
        "{warnings:?}"
    );
    Ok(())
}

fn ten_site_pages() -> Application {
    capped("DOCS_SITE_MAX_PAGES", "10")
}

#[laravel::test(app = ten_site_pages)]
async fn the_page_budget_stops_the_crawl(app: Application) -> laravel::Result<()> {
    let links: Vec<String> = (0..200).map(|index| format!("/p{index}")).collect();
    let links: Vec<&str> = links.iter().map(String::as_str).collect();
    let _http = fake_embeddings()
        .with("site.test/sitemap.xml", client::response().status(404))
        .with(
            "site.test/p*",
            html("Page", "A page of the site with its own words.", &[]),
        )
        .with("site.test/", html("Home", "The home page links many pages.", &links));
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(site_paths().await?.len(), 10);
    assert!(
        warnings(version.id)
            .await?
            .iter()
            .any(|w| w.contains("page limit reached"))
    );
    Ok(())
}

fn five_files() -> Application {
    capped("INGEST_MAX_FILES", "5")
}

#[laravel::test(app = five_files)]
async fn the_files_cap_applies_to_git_and_site_together(app: Application) -> laravel::Result<()> {
    let _http = five_pages();
    let repo = thin_repo();

    let version = index_repo(&app, &repo, LibraryOrigin::Operator).await?;

    assert_eq!(version.state, VersionState::Error);
    assert_eq!(
        version.error.as_deref(),
        Some("over the limit of 5 documentation files")
    );
    Ok(())
}

fn doc(path: &str, bytes: u64) -> DocFile {
    DocFile {
        path: path.to_owned(),
        abs: path.into(),
        bytes,
        format: context9_parser::Format::Md,
        url: None,
    }
}

async fn declared(url: &str) -> laravel::Result<(Library, LibraryVersion)> {
    let library = create!(Library {
        slug: "/acme/demo",
        kind: LibraryKind::Git,
        title: "demo",
        description: "",
        repo_url: "https://github.com/acme/demo",
        docs_url: url
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;
    Ok((library, version))
}

/// DNS cannot be faked, so the name here is one that resolves to a private address everywhere;
/// the guard itself is tested over redirects and private ranges in `net.rs`.
#[laravel::test(app = remote_only)]
async fn a_private_address_is_refused(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let (library, version) = declared("https://localhost/").await?;
    let (mut files, mut attached) = (Vec::new(), Vec::new());

    let warnings = docs_site::supplement(&library, &version, &mut files, None, &mut attached).await;

    assert!(files.is_empty());
    assert!(
        warnings.iter().any(|w| w.contains("private or local address")),
        "{warnings:?}"
    );
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test]
async fn the_owners_config_names_the_site_before_the_column(_app: Application) -> laravel::Result<()> {
    let (mut library, _) = declared("https://column.test/").await?;
    let config = RepoConfig {
        docs_url: Some("https://config.test/".to_owned()),
        ..RepoConfig::default()
    };
    let empty = RepoConfig::default();
    let site = |library: &Library, config| docs_site::site_url(library, config).map(String::from);

    assert_eq!(site(&library, Some(&config)).as_deref(), Some("https://config.test/"));
    assert_eq!(site(&library, Some(&empty)).as_deref(), Some("https://column.test/"));
    library.docs_url = Some("https://column.test:8443/".to_owned());
    assert_eq!(site(&library, None), None);
    Ok(())
}

#[laravel::test]
fn is_thin_counts_only_docs(_app: Application) {
    let config = Ingest::current();
    assert_eq!((config.docs_site_thin_files, config.docs_site_thin_bytes), (8, 60_000));
    let docs: Vec<DocFile> = (0..8).map(|index| doc(&format!("docs/{index}.md"), 7500)).collect();
    assert!(!docs_site::is_thin(&docs, &config));
    assert!(docs_site::is_thin(&docs[..7], &config), "too few files");

    let mut padded: Vec<DocFile> = (0..7).map(|index| doc(&format!("docs/{index}.md"), 9000)).collect();
    padded.push(doc("README.md", 90_000));
    padded.push(doc("examples/demo.rs", 90_000));
    assert!(
        docs_site::is_thin(&padded, &config),
        "a README and examples do not count"
    );
    for path in [
        "crates/widget/README.md",
        "LICENSE",
        "docs/licence.txt",
        "packages/a/MIT-LICENSE.txt",
        "LICENSE-APACHE-2.0.md",
        "COPYING.LESSER",
        "CHANGELOG.md",
        "packages/a/CHANGELOG-2.x.md",
        "docs/changes.rst",
        "changelog/1.2.md",
    ] {
        let mut padded: Vec<DocFile> = (0..7).map(|index| doc(&format!("docs/{index}.md"), 9000)).collect();
        padded.push(doc(path, 90_000));
        assert!(docs_site::is_thin(&padded, &config), "{path} does not count");
    }
    for path in [
        "docs/history-api.md",
        "docs/license-keys.md",
        "docs/software-license.md",
    ] {
        let mut named_alike: Vec<DocFile> = (0..7).map(|index| doc(&format!("docs/{index}.md"), 9000)).collect();
        named_alike.push(doc(path, 7500));
        assert!(!docs_site::is_thin(&named_alike, &config), "{path} is a guide");
    }

    let small: Vec<DocFile> = (0..20).map(|index| doc(&format!("docs/{index}.md"), 100)).collect();
    assert!(docs_site::is_thin(&small, &config), "too few bytes");
}
