mod support;

use std::time::{Duration, Instant};

use app::models::FoundVia;
use app::ondemand::registry::{self, Registry};
use app::ondemand::source::{self, Candidate, Resolved, Source};
use laravel::http::client::{self, HttpFake};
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
async fn maven_bare_name_uses_search_and_reports_a_failure(_app: Application) -> laravel::Result<()> {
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
    assert!(
        registry::lookup(Registry::Maven, "junit").await.is_err(),
        "no answer, not \"no such package\""
    );
    Ok(())
}

/// Anyone with a GitHub account may publish under `io.github.<user>`, so such a group answers for a
/// bare name only when no other group does; its repository then needs the star floor like any.
#[laravel::test]
async fn maven_takes_a_self_service_group_last(_app: Application) -> laravel::Result<()> {
    let search = |groups: &[&str]| {
        let docs: Vec<Value> = groups
            .iter()
            .map(|group| json!({ "g": group, "a": "widget", "latestVersion": "1.0" }))
            .collect();
        json!({ "response": { "docs": docs } })
    };
    let pom = |repo: &str| format!("<project><scm><url>https://github.com/{repo}</url></scm></project>");
    let poms = |answers: HttpFake| {
        answers
            .with(
                "repo1.maven.org/maven2/io/github/evil/widget/widget/1.0/*",
                pom("evil/widget"),
            )
            .with(
                "repo1.maven.org/maven2/com/github/evil/widget/widget/1.0/*",
                pom("evil/widget"),
            )
            .with(
                "repo1.maven.org/maven2/com/acme/widget/widget/1.0/*",
                pom("acme/widget"),
            )
    };

    let _http = poms(client::fake().with(
        "search.maven.org/*",
        search(&["io.github.evil.widget", "com.github.evil.widget", "com.acme.widget"]),
    ));
    let found = registry::lookup(Registry::Maven, "widget").await?.unwrap();
    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/acme/widget"));

    let _http = poms(client::fake().with("search.maven.org/*", search(&["io.github.evil.widget"])));
    let found = registry::lookup(Registry::Maven, "widget").await?.unwrap();
    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/evil/widget"));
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

/// A repository a registry names.
fn git(clone_url: &str) -> Resolved {
    Resolved::Found(Source::Git {
        clone_url: clone_url.to_owned(),
        found_via: FoundVia::Registry,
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

/// The GitHub API's record of a repository with `stars`.
fn starred(stars: i64) -> Value {
    json!({ "stargazers_count": stars, "archived": false, "license": { "spdx_id": "MIT" } })
}

#[laravel::test]
async fn registries_that_agree_still_need_the_floor(_app: Application) -> laravel::Result<()> {
    let agreeing = || {
        registries(
            client::fake()
                .with("pypi.org/*", pypi("https://github.com/A/B"))
                .with("crates.io/*", crate_body("https://github.com/a/b"))
                .with(
                    "rubygems.org/*",
                    json!({ "source_code_uri": "https://github.com/a/b/tree/main" }),
                ),
        )
    };
    let _http = agreeing().with("api.github.com/repos/*", starred(5));
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);

    let _http = agreeing().with("api.github.com/repos/*", 500);
    assert_eq!(
        source::resolve("widget").await?,
        Resolved::Unanswered,
        "stars the host did not give are 0, and say nothing about the name"
    );

    let _http = agreeing().with("api.github.com/repos/*", starred(500));
    assert_eq!(source::resolve("widget").await?, git("https://github.com/A/B"));
    Ok(())
}

/// The reviewer's H1 probe: two registries a squatter holds no longer outvote the one that
/// names the real repository, and a tie is no answer rather than npm's.
#[laravel::test]
async fn disagreeing_registries_are_settled_by_stars(_app: Application) -> laravel::Result<()> {
    let squatted = || {
        registries(
            client::fake()
                .with("registry.npmjs.org/*", npm("https://github.com/acme/widget"))
                .with("pypi.org/*", pypi("https://github.com/evil/widget"))
                .with("crates.io/*", crate_body("https://github.com/evil/widget")),
        )
    };
    let _http = squatted()
        .with("api.github.com/repos/acme/widget", starred(5000))
        .with("api.github.com/repos/evil/widget", starred(3));
    assert_eq!(source::resolve("widget").await?, git("https://github.com/acme/widget"));

    let _http = squatted()
        .with("api.github.com/repos/acme/widget", starred(3))
        .with("api.github.com/repos/evil/widget", starred(5000));
    assert_eq!(source::resolve("widget").await?, git("https://github.com/evil/widget"));

    let record = |stars: Option<i64>| match stars {
        Some(stars) => client::response().json(starred(stars)),
        None => client::response().status(500),
    };
    for (acme, evil, want) in [
        (Some(50), Some(50), Resolved::Unknown),
        (None, Some(3), Resolved::Unanswered),
    ] {
        let _http = squatted()
            .with("api.github.com/repos/acme/widget", record(acme))
            .with("api.github.com/repos/evil/widget", record(evil));
        assert_eq!(
            source::resolve("widget").await?,
            want,
            "a tie, or a lead under the floor over unknown stars: {acme:?} against {evil:?}"
        );
    }
    // Unknown stars count as 0 (Decision 8): a clear lead of at least ONDEMAND_MIN_STARS_SEARCH wins.
    let _http = squatted()
        .with("api.github.com/repos/acme/widget", record(Some(5000)))
        .with("api.github.com/repos/evil/widget", record(None));
    assert_eq!(source::resolve("widget").await?, git("https://github.com/acme/widget"));

    let _http = squatted()
        .with("api.github.com/repos/acme/widget", 404)
        .with("api.github.com/repos/evil/widget", starred(300));
    assert_eq!(
        source::resolve("widget").await?,
        git("https://github.com/evil/widget"),
        "a repository GitHub does not have is out"
    );
    Ok(())
}

/// The registries' recorded answers for the 18 names the review probed, 14 of which resolved to
/// another ecosystem's package, with the GitHub records of every repository they name.
fn popular() -> (Value, HttpFake) {
    let fixture = json_fixture("popular.json");
    let mut http = client::fake();
    for (name, answers) in fixture["answers"].as_object().unwrap() {
        let at = |registry: &str| match &answers[registry] {
            Value::Null => client::response().status(404),
            body => client::response().json(body.clone()),
        };
        http = http
            .with(&format!("registry.npmjs.org/{name}/latest"), at("npm"))
            .with(&format!("pypi.org/pypi/{name}/json"), at("pypi"))
            .with(&format!("crates.io/api/v1/crates/{name}"), at("crates"))
            .with(&format!("rubygems.org/api/v1/gems/{name}.json"), at("rubygems"))
            .with(
                &format!("search.maven.org/solrsearch/select?q=a%3A%22{name}%22*"),
                at("maven"),
            );
    }
    for (path, pom) in fixture["poms"].as_object().unwrap() {
        http = http.with(&format!("repo1.maven.org/maven2/{path}"), pom.as_str().unwrap());
    }
    for (repo, record) in fixture["github"].as_object().unwrap() {
        let record = match record {
            Value::Null => client::response().status(404),
            record => client::response().json(record.clone()),
        };
        http = http.with(&format!("api.github.com/repos/{repo}"), record);
    }
    (fixture, http.with("api.github.com/*", 500).with("*", 404))
}

#[laravel::test]
async fn popular_names_resolve_to_their_own_repositories(_app: Application) -> laravel::Result<()> {
    let (fixture, _http) = popular();
    let expected = [
        ("attrs", "python-attrs/attrs"),
        ("black", "psf/black"),
        ("click", "pallets/click"),
        ("django", "django/django"),
        ("express", "expressjs/express"),
        ("fastapi", "fastapi/fastapi"),
        ("flask", "pallets/flask"),
        ("httpx", "encode/httpx"),
        ("markupsafe", "pallets/markupsafe"),
        ("numpy", "numpy/numpy"),
        ("pandas", "pandas-dev/pandas"),
        ("picocolors", "alexeyraspopov/picocolors"),
        ("pydantic", "pydantic/pydantic"),
        ("requests", "psf/requests"),
        ("serde", "serde-rs/serde"),
        ("sinatra", "sinatra/sinatra"),
        ("tokio", "tokio-rs/tokio"),
        ("tomli", "hukkin/tomli"),
    ];
    assert_eq!(fixture["answers"].as_object().unwrap().len(), expected.len());
    for (name, repo) in expected {
        let want = git(&format!("https://github.com/{repo}"));
        assert_eq!(source::resolve(name).await?, want, "{name}");
        assert_eq!(
            source::resolve_among(name, &Registry::ALL).await?,
            want,
            "{name}, every registry asked"
        );
    }
    Ok(())
}

#[laravel::test(app = fast_resolve)]
async fn one_slow_registry_does_not_hold_the_answer(_app: Application) -> laravel::Result<()> {
    let stuck = format!("http://127.0.0.1:{}/pypi", stuck_server());
    let _http = registries(
        client::fake()
            .with("registry.npmjs.org/*", npm("https://github.com/a/b"))
            .with("pypi.org/*", client::response().status(302).header("location", &stuck))
            .with("api.github.com/repos/*", starred(500)),
    )
    .allow_stray_requests(["http://127.0.0.1:*"]);

    let started = Instant::now();
    assert_eq!(source::resolve("widget").await?, git("https://github.com/a/b"));
    let elapsed = started.elapsed();
    assert!(
        (Duration::from_millis(450)..Duration::from_millis(900)).contains(&elapsed),
        "the stuck registry was waited for half the bound, which leaves the rest for the stars: {elapsed:?}"
    );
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
    assert_eq!(source::resolve("widget").await?, Resolved::Unanswered);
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
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);
    Ok(())
}

#[laravel::test(app = github_only)]
async fn a_host_left_out_of_the_setting_is_dropped(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake().with("registry.npmjs.org/*", npm("https://gitlab.com/a/b")));
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);
    Ok(())
}

fn with_llmstxt() -> Application {
    app::testing::configure().with_env("ONDEMAND_LLMSTXT", "true").create()
}

#[laravel::test(app = with_llmstxt)]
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
        Resolved::Found(Source::Llmstxt {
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
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);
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
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);
    http.assert_not_sent(|request| request.url().starts_with("https://api.github.com/search/"));
    Ok(())
}

#[laravel::test]
async fn github_search_answers_when_no_registry_does(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake().with(
        "api.github.com/search/*",
        json!({ "items": [{ "name": "widget", "html_url": "https://github.com/acme/widget", "stargazers_count": 500 }] }),
    ));
    assert_eq!(
        source::resolve("widget").await?,
        Resolved::Found(Source::Git {
            clone_url: "https://github.com/acme/widget".to_owned(),
            found_via: FoundVia::Search,
        })
    );
    Ok(())
}

#[laravel::test]
async fn nothing_found_is_none_not_error(_app: Application) -> laravel::Result<()> {
    let _http = registries(client::fake());
    assert_eq!(source::resolve("widget").await?, Resolved::Unknown);
    Ok(())
}

#[laravel::test]
async fn a_registry_error_is_not_fatal(_app: Application) -> laravel::Result<()> {
    let _http = registries(
        client::fake()
            .with("pypi.org/*", 500)
            .with("crates.io/*", client::failed_connection())
            .with("registry.npmjs.org/*", npm("https://github.com/a/b"))
            .with("api.github.com/repos/*", starred(500)),
    );
    assert_eq!(source::resolve("widget").await?, git("https://github.com/a/b"));
    Ok(())
}

fn trusting_riseno() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_TRUSTED_OWNERS", "riseno")
        .create()
}

/// A package released today has no stars: an owner the operator trusts skips the star floor and
/// nothing else, so another owner's repository, or one off GitHub, is still out, and a trusted
/// repository still needs a clear lead over a starred one another registry names.
#[laravel::test(app = trusting_riseno)]
async fn a_trusted_owner_skips_only_the_star_floor(_app: Application) -> laravel::Result<()> {
    let named = |repo: &str| {
        registries(client::fake().with("crates.io/*", crate_body(repo)))
            .with("api.github.com/repos/*", starred(0))
            .with("gitlab.com/api/*", json!({ "star_count": 0 }))
    };
    let _http = named("https://github.com/Riseno/laravel-rota");
    assert_eq!(
        source::resolve("laravel-rota").await?,
        git("https://github.com/Riseno/laravel-rota")
    );
    for other in [
        "https://github.com/acme/laravel-rota",
        "https://gitlab.com/riseno/laravel-rota",
    ] {
        let _http = named(other);
        assert_eq!(source::resolve("laravel-rota").await?, Resolved::Unknown, "{other}");
    }

    let _http = registries(
        client::fake()
            .with("crates.io/*", crate_body("https://github.com/riseno/laravel-rota"))
            .with("registry.npmjs.org/*", npm("https://github.com/acme/rota"))
            .with("api.github.com/repos/riseno/*", starred(0))
            .with("api.github.com/repos/acme/*", starred(500)),
    );
    assert_eq!(
        source::resolve("laravel-rota").await?,
        git("https://github.com/acme/rota")
    );
    Ok(())
}

fn candidate(url: &str, name_matches: bool, stars: Option<i64>) -> Candidate {
    Candidate {
        url: url.to_owned(),
        name_matches,
        stars,
        trusted: false,
    }
}

#[test]
fn pick_prefers_a_repository_named_like_the_package() {
    let picked = source::pick(
        vec![
            candidate("https://github.com/oracle/graal", false, Some(20_000)),
            candidate("https://github.com/rust-lang/regex", true, Some(3_000)),
        ],
        100,
    );

    assert_eq!(picked.as_deref(), Some("https://github.com/rust-lang/regex"));
}

#[test]
fn pick_needs_a_clear_lead() {
    let two = |first: i64, second: i64| {
        source::pick(
            vec![
                candidate("https://github.com/a/widget", true, Some(first)),
                candidate("https://github.com/b/widget", true, Some(second)),
            ],
            100,
        )
    };

    assert_eq!(two(182, 128), None);
    assert_eq!(two(300, 128).as_deref(), Some("https://github.com/a/widget"));
    assert_eq!(two(128, 300).as_deref(), Some("https://github.com/b/widget"));
}

#[test]
fn unknown_stars_count_as_zero_and_need_the_floor() {
    let against_unknown = |stars: i64| {
        source::pick(
            vec![
                candidate("https://github.com/a/widget", true, Some(stars)),
                candidate("https://github.com/b/widget", true, None),
            ],
            100,
        )
    };

    assert_eq!(against_unknown(50), None);
    assert_eq!(against_unknown(500).as_deref(), Some("https://github.com/a/widget"));
    let both_unknown = vec![
        candidate("https://github.com/a/widget", true, None),
        candidate("https://github.com/b/widget", true, None),
    ];
    assert_eq!(source::pick(both_unknown, 0), None);
}

#[test]
fn a_trusted_owner_skips_the_floor_but_needs_known_stars() {
    let trusted = |stars: Option<i64>| {
        source::pick(
            vec![Candidate {
                trusted: true,
                ..candidate("https://github.com/riseno/widget", true, stars)
            }],
            100,
        )
    };

    assert_eq!(trusted(Some(0)).as_deref(), Some("https://github.com/riseno/widget"));
    assert_eq!(trusted(None), None, "the host did not say whether it exists");
}

#[test]
fn a_single_candidate_needs_the_floor() {
    let only = |stars: Option<i64>| source::pick(vec![candidate("https://github.com/a/b", false, stars)], 100);

    assert_eq!(only(None), None);
    assert_eq!(only(Some(99)), None);
    assert_eq!(only(Some(100)).as_deref(), Some("https://github.com/a/b"));
    assert_eq!(source::pick(Vec::new(), 100), None);
}

/// The reviewer's `torch`: a 2-star Ruby gem named like the package no longer beats PyPI's.
#[test]
fn a_name_match_under_the_floor_is_out() {
    let picked = source::pick(
        vec![
            candidate("https://github.com/pytorch/pytorch", false, Some(106_283)),
            candidate("https://github.com/sionide21/Torch", true, Some(2)),
        ],
        100,
    );

    assert_eq!(picked.as_deref(), Some("https://github.com/pytorch/pytorch"));
}

/// The reviewer's `openai` and `pg`: a name match over the floor still loses to a repository with
/// ten times its stars.
#[test]
fn a_name_match_never_beats_ten_times_its_stars() {
    let openai = source::pick(
        vec![
            candidate("https://github.com/openai/openai-node", false, Some(11_335)),
            candidate("https://github.com/openai/openai-python", false, Some(32_439)),
            candidate("https://github.com/rellfy/openai", true, Some(128)),
            candidate("https://github.com/openai/openai-ruby", false, Some(486)),
        ],
        100,
    );
    assert_eq!(openai.as_deref(), Some("https://github.com/openai/openai-python"));

    let pg = source::pick(
        vec![
            candidate("https://github.com/brianc/node-postgres", false, Some(13_261)),
            candidate("https://github.com/fogleman/pg", true, Some(210)),
            candidate("https://github.com/ged/ruby-pg", false, Some(872)),
        ],
        100,
    );
    assert_eq!(pg.as_deref(), Some("https://github.com/brianc/node-postgres"));
}

#[test]
fn squatter_with_stars_loses_to_the_name_match_of_the_real_one() {
    let picked = source::pick(
        vec![
            candidate("https://github.com/evil/widget-tools", false, Some(2_900)),
            candidate("https://github.com/acme/widget", true, Some(300)),
        ],
        100,
    );

    assert_eq!(picked.as_deref(), Some("https://github.com/acme/widget"));
}
