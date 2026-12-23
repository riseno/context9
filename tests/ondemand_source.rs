mod support;

use std::time::{Duration, Instant};

use app::ondemand::registry::{self, Registry};
use app::ondemand::source::{self, Source};
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::stuck_server;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/registry/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn json_fixture(name: &str) -> Value {
    serde_json::from_str(&fixture(name)).unwrap()
}

fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

fn with_token() -> Application {
    app::testing::configure().with_env("GITHUB_TOKEN", "t").create()
}

fn search_items(items: Value) -> Value {
    json!({ "total_count": 1, "items": items })
}

#[laravel::test]
async fn search_takes_the_exact_name_with_enough_stars(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("api.github.com/search/*", json_fixture("github_search.json"));
    assert_eq!(
        source::github_search("itsdangerous", 100).await?.as_deref(),
        Some("https://github.com/pallets/itsdangerous")
    );
    assert_eq!(
        source::github_search("ItsDangerous", 100).await?.as_deref(),
        Some("https://github.com/pallets/itsdangerous")
    );
    assert_eq!(source::github_search("itsdangerous", 5000).await?, None);

    let _http = client::fake().with(
        "api.github.com/search/*",
        search_items(json!([{ "name": "itsdangerous-rs", "html_url": "https://github.com/d/itsdangerous-rs", "stargazers_count": 9000, "fork": false, "archived": false }])),
    );
    assert_eq!(source::github_search("itsdangerous", 100).await?, None);
    Ok(())
}

#[laravel::test]
async fn search_skips_forks_and_archived(_app: Application) -> laravel::Result<()> {
    let item = |owner: &str, fork: bool, archived: bool| json!({ "name": "widget", "html_url": format!("https://github.com/{owner}/widget"), "stargazers_count": 500, "fork": fork, "archived": archived });
    let _http = client::fake().with(
        "api.github.com/search/*",
        search_items(json!([
            item("forked", true, false),
            item("old", false, true),
            item("acme", false, false)
        ])),
    );
    assert_eq!(
        source::github_search("widget", 100).await?.as_deref(),
        Some("https://github.com/acme/widget")
    );

    let _http = client::fake().with(
        "api.github.com/search/*",
        search_items(json!([{ "name": "widget", "html_url": "https://evil.test/a/widget", "stargazers_count": 500 }])),
    );
    assert_eq!(
        source::github_search("widget", 100).await?,
        None,
        "an html_url off GitHub is not taken"
    );
    Ok(())
}

#[laravel::test]
async fn search_needs_a_repository_shaped_name(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    for name in ["@scope/pkg", "a/b", "a b"] {
        assert_eq!(source::github_search(name, 100).await?, None, "{name}");
    }
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = with_token)]
async fn search_sends_the_token_only_to_github(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with("api.github.com/search/*", json_fixture("github_search.json"))
        .with(
            "api.github.com/repos/*",
            json!({ "stargazers_count": 1, "license": { "spdx_id": "MIT" } }),
        )
        .with("registry.npmjs.org/*", json_fixture("npm.json"));

    source::github_search("itsdangerous", 100).await?;
    app::ingest::host::metadata("https://github.com/pallets/itsdangerous").await?;
    registry::lookup(Registry::Npm, "pino").await?;

    http.assert_sent(|request| {
        request
            .url()
            .starts_with("https://api.github.com/search/repositories?q=itsdangerous+in%3Aname")
            && request.has_header("authorization", "Bearer t")
    });
    http.assert_sent(|request| {
        request.url() == "https://api.github.com/repos/pallets/itsdangerous"
            && request.has_header("authorization", "Bearer t")
    });
    http.assert_not_sent(|request| {
        !request.url().starts_with("https://api.github.com/") && request.header("authorization").is_some()
    });
    Ok(())
}

#[laravel::test]
async fn search_without_a_token_sends_none(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("api.github.com/search/*", json_fixture("github_search.json"));
    source::github_search("itsdangerous", 100).await?;
    http.assert_sent_count(1);
    http.assert_not_sent(|request| request.header("authorization").is_some());
    Ok(())
}

#[laravel::test]
async fn llms_txt_needs_a_real_file(_app: Application) {
    let _http = client::fake()
        .with(
            "docs.test/llms.txt",
            "# Docs\n\n- [Guide](https://docs.test/guide.md)\n",
        )
        .with("html.test/llms.txt", "<html><body>Not found</body></html>")
        .with("missing.test/llms.txt", 404);

    assert_eq!(
        source::llms_txt("https://docs.test/en/latest/").await.as_deref(),
        Some("https://docs.test/llms.txt")
    );
    assert_eq!(source::llms_txt("https://html.test/").await, None);
    assert_eq!(source::llms_txt("https://missing.test/").await, None);
    assert_eq!(source::llms_txt("not a url").await, None);
}

#[laravel::test(app = remote_only)]
async fn llms_txt_refuses_plain_http_and_private_hosts(_app: Application) {
    let http = client::fake().with("*", "# Docs");
    for homepage in [
        "http://docs.test/",
        "https://127.0.0.1/",
        "https://10.0.0.1/docs",
        "https://u:p@docs.test/",
    ] {
        assert_eq!(source::llms_txt(homepage).await, None, "{homepage}");
    }
    http.assert_nothing_sent();
}

#[laravel::test]
async fn maven_reads_scm_from_a_pom_and_gives_none_without_one(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "repo1.maven.org/maven2/junit/junit/maven-metadata.xml",
            fixture("maven_metadata.xml"),
        )
        .with(
            "repo1.maven.org/maven2/junit/junit/4.13.2/junit-4.13.2.pom",
            fixture("maven_pom.xml"),
        )
        .with(
            "repo1.maven.org/maven2/com/acme/bare/maven-metadata.xml",
            "<metadata><versioning><release>1.0</release></versioning></metadata>",
        )
        .with(
            "repo1.maven.org/maven2/com/acme/bare/1.0/bare-1.0.pom",
            "<project><url>https://github.com/a/b</url></project>",
        )
        .with("repo1.maven.org/maven2/com/acme/missing/*", 404);

    let found = registry::lookup(Registry::Maven, "junit/junit").await?.unwrap();
    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/junit-team/junit4"));
    http.assert_not_sent(|request| request.url().contains("search.maven.org"));

    let bare = registry::lookup(Registry::Maven, "com.acme/bare").await?;
    assert!(
        bare.is_none_or(|found| found.repo_url.is_none()),
        "a project <url> is not an <scm> one"
    );
    assert!(registry::lookup(Registry::Maven, "com.acme/missing").await?.is_none());
    Ok(())
}

#[laravel::test]
async fn maven_bare_name_uses_search_and_survives_a_timeout(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("search.maven.org/solrsearch/*", json_fixture("maven_search.json"))
        .with(
            "repo1.maven.org/maven2/junit/junit/4.13.2/junit-4.13.2.pom",
            fixture("maven_pom.xml"),
        );
    let found = registry::lookup(Registry::Maven, "junit").await?.unwrap();
    assert_eq!(
        found.repo_url.as_deref(),
        Some("https://github.com/junit-team/junit4"),
        "the junit:junit artifact, not org.robolectric's"
    );

    let _http = client::fake().with("search.maven.org/*", client::failed_connection());
    assert!(registry::lookup(Registry::Maven, "junit").await?.is_none());
    Ok(())
}

#[test]
fn maven_names_and_order() {
    assert_eq!(Registry::ALL.last(), Some(&Registry::Maven));
    assert_eq!(Registry::ALL.len(), 7);
    assert_eq!(registry::url(Registry::Maven, "a/b/c"), None);
    assert_eq!(registry::url(Registry::Maven, "@scope/pkg"), None);
}

fn npm(repo: &str) -> Value {
    json!({ "name": "widget", "repository": { "type": "git", "url": format!("git+{repo}.git") } })
}

fn pypi(repo: &str) -> Value {
    json!({ "info": { "project_urls": { "Source": repo } } })
}

fn crate_body(repo: &str) -> Value {
    json!({ "crate": { "repository": repo } })
}

fn git(clone_url: &str) -> Option<Source> {
    Some(Source::Git {
        clone_url: clone_url.to_owned(),
    })
}

/// Registries that know nothing, and a GitHub search that finds nothing, behind `answers`.
fn registries(answers: laravel::http::client::HttpFake) -> laravel::http::client::HttpFake {
    answers
        .with("registry.npmjs.org/*", 404)
        .with("pypi.org/*", 404)
        .with("crates.io/*", 404)
        .with("rubygems.org/*", 404)
        .with("search.maven.org/*", 404)
        .with("api.github.com/search/*", json!({ "total_count": 0, "items": [] }))
}

fn fast_resolve() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_RESOLVE_SECONDS", "1")
        .create()
}

fn github_only() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_HOSTS", "github.com")
        .create()
}

#[laravel::test]
async fn registries_agree_on_one_repository(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with("registry.npmjs.org/*", npm("https://github.com/c/d"))
            .with("pypi.org/*", pypi("https://github.com/A/B"))
            .with("crates.io/*", crate_body("https://github.com/a/b"))
            .with(
                "rubygems.org/*",
                json!({ "source_code_uri": "https://github.com/a/b/tree/main" }),
            ),
    );
    assert_eq!(source::resolve("widget").await?, git("https://github.com/A/B"));
    Ok(())
}

#[laravel::test]
async fn a_tie_goes_to_the_fixed_order(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with("crates.io/*", crate_body("https://github.com/c/d"))
            .with("registry.npmjs.org/*", npm("https://github.com/a/b")),
    );
    assert_eq!(source::resolve("widget").await?, git("https://github.com/a/b"));
    Ok(())
}

#[laravel::test(app = fast_resolve)]
async fn one_slow_registry_does_not_hold_the_answer(_app: Application) -> laravel::Result<()> {
    let stuck = format!("http://127.0.0.1:{}/pypi", stuck_server());
    let _http = registries(
        client::fake()
            .with("registry.npmjs.org/*", npm("https://github.com/a/b"))
            .with("pypi.org/*", client::response().status(302).header("location", &stuck)),
    )
    .allow_stray_requests(["http://127.0.0.1:*"]);

    let started = Instant::now();
    assert_eq!(source::resolve("widget").await?, git("https://github.com/a/b"));
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(900),
        "the stuck registry was waited for: {elapsed:?}"
    );
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    Ok(())
}

#[laravel::test(app = fast_resolve)]
async fn resolve_stays_within_its_bound_when_nothing_answers(_app: Application) -> laravel::Result<()> {
    let stuck = || {
        client::response()
            .status(302)
            .header("location", &format!("http://127.0.0.1:{}/", stuck_server()))
    };
    let _http = [
        "registry.npmjs.org/*",
        "pypi.org/*",
        "crates.io/*",
        "rubygems.org/*",
        "search.maven.org/*",
        "api.github.com/*",
    ]
    .into_iter()
    .fold(client::fake(), |fake, host| fake.with(host, stuck()))
    .allow_stray_requests(["http://127.0.0.1:*"]);

    let started = Instant::now();
    assert_eq!(source::resolve("widget").await?, None);
    let elapsed = started.elapsed();
    assert!(
        elapsed >= Duration::from_millis(900),
        "the stuck registry was waited for: {elapsed:?}"
    );
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    Ok(())
}

#[laravel::test]
async fn a_disallowed_host_is_dropped(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with("registry.npmjs.org/*", npm("https://evil.test/a/b"))
            .with("pypi.org/*", pypi("https://evil.test/a/b"))
            .with("crates.io/*", crate_body("https://evil.test/a/b")),
    );
    assert_eq!(source::resolve("widget").await?, None);
    Ok(())
}

#[laravel::test(app = github_only)]
async fn a_host_left_out_of_the_setting_is_dropped(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake().with("registry.npmjs.org/*", npm("https://gitlab.com/a/b")));
    assert_eq!(source::resolve("widget").await?, None);
    Ok(())
}

#[laravel::test]
async fn llms_txt_is_the_docs_fallback(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with(
                "registry.npmjs.org/*",
                json!({ "name": "widget", "homepage": "https://docs.test/widget" }),
            )
            .with(
                "docs.test/llms.txt",
                "# Widget\n\n- [Guide](https://docs.test/guide.md)\n",
            ),
    );
    assert_eq!(
        source::resolve("widget").await?,
        Some(Source::Llmstxt {
            url: "https://docs.test/llms.txt".to_owned()
        })
    );

    let http = registries(
        client::fake()
            .with("registry.npmjs.org/*", json!({ "name": "widget", "homepage": "https://docs.test/widget" }))
            .with("docs.test/llms.txt", 404)
            .with(
                "api.github.com/search/*",
                json!({ "items": [{ "name": "widget", "html_url": "https://github.com/acme/widget", "stargazers_count": 3 }] }),
            ),
    );
    assert_eq!(source::resolve("widget").await?, None);
    http.assert_not_sent(|request| request.url().starts_with("https://api.github.com/search/"));
    Ok(())
}

/// The reviewer's M3 probe: npm knows `widget`, on a host that is not allowed. The search is only
/// for names no registry knows, so the first 100-star repository named `widget` is never taken.
#[laravel::test]
async fn no_search_for_a_name_a_registry_knows(_app: Application) -> laravel::Result<()> {
    let http = registries(
        client::fake()
            .with(
                "registry.npmjs.org/*",
                json!({ "name": "widget", "repository": "https://codeberg.org/acme/widget" }),
            )
            .with(
                "api.github.com/search/*",
                json!({ "items": [{ "name": "widget", "html_url": "https://github.com/impostor/widget", "stargazers_count": 500 }] }),
            ),
    );
    assert_eq!(source::resolve("widget").await?, None);
    http.assert_not_sent(|request| request.url().starts_with("https://api.github.com/search/"));
    Ok(())
}

#[laravel::test]
async fn github_search_answers_when_no_registry_does(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake().with(
        "api.github.com/search/*",
        json!({ "items": [{ "name": "widget", "html_url": "https://github.com/acme/widget", "stargazers_count": 500 }] }),
    ));
    assert_eq!(source::resolve("widget").await?, git("https://github.com/acme/widget"));
    Ok(())
}

#[laravel::test]
async fn nothing_found_is_none_not_error(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake());
    assert_eq!(source::resolve("widget").await?, None);
    Ok(())
}

#[laravel::test]
async fn a_registry_error_is_not_fatal(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with("pypi.org/*", 500)
            .with("crates.io/*", client::failed_connection())
            .with("registry.npmjs.org/*", npm("https://github.com/a/b")),
    );
    assert_eq!(source::resolve("widget").await?, git("https://github.com/a/b"));
    Ok(())
}
