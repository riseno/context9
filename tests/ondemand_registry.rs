use app::ondemand::registry::{self, Registry};
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/registry/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn parse(registry: Registry, body: &Value, name: &str) -> Option<registry::Found> {
    registry::parse(registry, &serde_json::to_vec(body).unwrap(), name)
}

fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

#[test]
fn parse_reads_each_registry_fixture() {
    for (registry, file, name, repo, homepage) in [
        (
            Registry::Npm,
            "npm",
            "pino",
            "https://github.com/pinojs/pino",
            Some("https://getpino.io"),
        ),
        (
            Registry::PyPi,
            "pypi",
            "itsdangerous",
            "https://github.com/pallets/itsdangerous",
            Some("https://itsdangerous.palletsprojects.com/"),
        ),
        (
            Registry::Crates,
            "crates",
            "serde",
            "https://github.com/serde-rs/serde",
            Some("https://serde.rs"),
        ),
        (
            Registry::Packagist,
            "packagist",
            "monolog/monolog",
            "https://github.com/Seldaek/monolog",
            Some("https://github.com/Seldaek/monolog"),
        ),
        (
            Registry::RubyGems,
            "rubygems",
            "rails",
            "https://github.com/rails/rails",
            Some("https://rubyonrails.org"),
        ),
        (
            Registry::Go,
            "go",
            "github.com/gin-gonic/gin",
            "https://github.com/gin-gonic/gin",
            None,
        ),
    ] {
        let found = parse(registry, &fixture(file), name).unwrap_or_else(|| panic!("{file}"));
        assert_eq!(found.repo_url.as_deref(), Some(repo), "{file}");
        assert_eq!(found.homepage.as_deref(), homepage, "{file}");
    }
}

#[test]
fn parse_takes_what_a_registry_offers_and_nothing_else() {
    let npm = |body: Value| parse(Registry::Npm, &body, "x").and_then(|found| found.repo_url);
    assert_eq!(
        npm(json!({ "repository": "github:o/r" })).as_deref(),
        Some("https://github.com/o/r")
    );
    assert_eq!(
        npm(json!({ "repository": "o/r" })).as_deref(),
        Some("https://github.com/o/r")
    );
    assert_eq!(npm(json!({ "repository": { "url": 7 } })), None);
    assert_eq!(npm(json!({ "repository": ["https://github.com/o/r"] })), None);
    assert_eq!(npm(json!("not an object")), None);

    let pypi = parse(
        Registry::PyPi,
        &json!({ "info": { "home_page": "https://github.com/o/r", "project_urls": { "source code": "https://gitlab.com/g/p" } } }),
        "x",
    )
    .unwrap();
    assert_eq!(
        pypi.repo_url.as_deref(),
        Some("https://gitlab.com/g/p"),
        "project URL keys are case-insensitive"
    );
    let pypi = parse(
        Registry::PyPi,
        &json!({ "info": { "home_page": null, "project_urls": { "Homepage": "https://github.com/hukkin/tomli", "Changelog": "https://github.com/hukkin/tomli/blob/master/CHANGELOG.md" } } }),
        "tomli",
    )
    .unwrap();
    assert_eq!(
        pypi.repo_url.as_deref(),
        Some("https://github.com/hukkin/tomli"),
        "a repository given only as the homepage project URL"
    );
    let pypi = parse(
        Registry::PyPi,
        &json!({ "info": { "home_page": "https://www.tensorflow.org/", "project_urls": { "Download": "https://github.com/tensorflow/tensorflow/tags", "Homepage": "https://www.tensorflow.org/" } } }),
        "tensorflow",
    )
    .unwrap();
    assert_eq!(
        pypi.repo_url.as_deref(),
        Some("https://github.com/tensorflow/tensorflow"),
        "a download link names the repository it is taken from"
    );
    let pypi = parse(
        Registry::PyPi,
        &json!({ "info": { "home_page": "https://docs.test/" } }),
        "x",
    )
    .unwrap();
    assert_eq!(
        (pypi.repo_url, pypi.homepage.as_deref()),
        (None, Some("https://docs.test/"))
    );

    for (name, repo) in [("x", None), ("R", Some("https://github.com/o/r"))] {
        let found = parse(
            Registry::PyPi,
            &json!({ "info": { "home_page": "https://github.com/o/r" } }),
            name,
        )
        .unwrap();
        assert_eq!(
            found.repo_url.as_deref(),
            repo,
            "a homepage names a repository only of the package's name"
        );
    }
    let gem = json!({ "homepage_uri": "https://github.com/akxcv/serde.rb", "source_code_uri": null });
    assert_eq!(parse(Registry::RubyGems, &gem, "serde").unwrap().repo_url, None);
    let npm = json!({ "repository": "github:npm/security-holder" });
    assert_eq!(
        parse(Registry::Npm, &npm, "django").unwrap().repo_url.as_deref(),
        Some("https://github.com/npm/security-holder"),
        "a repository field names its repository whatever it is called"
    );

    let go = parse(Registry::Go, &json!({ "Version": "v1.0.0" }), "github.com/o/r/v2").unwrap();
    assert_eq!(go.repo_url.as_deref(), Some("https://github.com/o/r"));
    let packagist = parse(Registry::Packagist, &json!({ "packages": {} }), "a/b");
    assert!(packagist.is_none_or(|found| found.repo_url.is_none()));
}

#[test]
fn clean_repo_url_table() {
    for raw in [
        "https://github.com/o/r",
        "git+https://github.com/o/r.git",
        "git://github.com/o/r",
        "http://github.com/o/r",
        "github:o/r",
        "o/r",
        "git@github.com:o/r.git",
        "https://github.com/o/r/",
        "https://github.com/o/r#readme",
        "https://github.com/o/r/tree/main/docs",
        "https://github.com/o/r/blob/main/README.md",
        "https://github.com/o/r/issues",
        "https://github.com/o/r/tags",
        "https://github.com/o/r/releases/download/v1.0/r.tar.gz",
        "https://github.com/o/r/archive/refs/tags/v1.0.tar.gz",
        "https://www.github.com/o/r",
    ] {
        let expected = match raw.contains("www.") {
            true => "https://www.github.com/o/r",
            false => "https://github.com/o/r",
        };
        assert_eq!(registry::clean_repo_url(raw).as_deref(), Some(expected), "{raw}");
    }
    assert_eq!(
        registry::clean_repo_url("gitlab:g/p").as_deref(),
        Some("https://gitlab.com/g/p")
    );
    let long = format!("https://github.com/o/{}", "r".repeat(10_000));
    for raw in [
        "ssh://git@github.com/o/r",
        "git+ssh://git@github.com/o/r.git",
        "https://u:p@github.com/o/r",
        "https://u@github.com/o/r",
        "https://github.com/o",
        "https://github.com/o/r/extra/deep",
        "file:///etc",
        "",
        long.as_str(),
        "https://github.com/o/r\n",
        " https://github.com/o/r",
        "https://github.com/o/r?x=1",
        "https://github.com/o/r\\x",
        "javascript:alert(1)",
        "https://github.com:8443/o/r",
        "http://github.com:80/o/r",
        "git@github.com:8443:o/r",
        "https://github.com./o/r",
        "https://140.82.112.3/o/r",
        "https://[::1]/o/r",
    ] {
        assert_eq!(registry::clean_repo_url(raw), None, "{raw:?}");
    }
}

#[test]
fn url_encodes_and_refuses() {
    let url = |registry, name| registry::url(registry, name);
    assert_eq!(
        url(Registry::Npm, "@scope/pkg").as_deref(),
        Some("https://registry.npmjs.org/@scope%2Fpkg/latest")
    );
    assert_eq!(
        url(Registry::Npm, "pino").as_deref(),
        Some("https://registry.npmjs.org/pino/latest")
    );
    assert_eq!(
        url(Registry::PyPi, "zope.interface").as_deref(),
        Some("https://pypi.org/pypi/zope.interface/json")
    );
    assert_eq!(
        url(Registry::Crates, "serde").as_deref(),
        Some("https://crates.io/api/v1/crates/serde")
    );
    assert_eq!(
        url(Registry::Packagist, "Monolog/Monolog").as_deref(),
        Some("https://repo.packagist.org/p2/monolog/monolog.json")
    );
    assert_eq!(
        url(Registry::RubyGems, "rails").as_deref(),
        Some("https://rubygems.org/api/v1/gems/rails.json")
    );
    assert_eq!(
        url(Registry::Go, "github.com/BurntSushi/toml").as_deref(),
        Some("https://proxy.golang.org/github.com/!burnt!sushi/toml/@latest")
    );
    for (registry, name) in [
        (Registry::Packagist, "pino"),
        (Registry::Go, "pino"),
        (Registry::Npm, "a b"),
        (Registry::Npm, "a/b"),
        (Registry::PyPi, "@scope/pkg"),
        (Registry::Crates, "a.b"),
        (Registry::RubyGems, "a/b"),
        (Registry::Packagist, "a/b/c"),
        (Registry::Npm, "../x"),
    ] {
        assert_eq!(url(registry, name), None, "{registry:?} {name}");
    }
}

#[laravel::test]
async fn lookup_maps_404_to_none_and_garbage_to_error(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("registry.npmjs.org/missing/*", 404)
        .with("registry.npmjs.org/html/*", "<html>")
        .with("registry.npmjs.org/huge/*", "x".repeat(9 * 1024 * 1024))
        .with("registry.npmjs.org/broken/*", 500)
        .with("registry.npmjs.org/pino/*", fixture("npm"));

    assert!(registry::lookup(Registry::Npm, "missing").await?.is_none());
    assert!(registry::lookup(Registry::Npm, "html").await.is_err());
    assert!(registry::lookup(Registry::Npm, "huge").await.is_err());
    assert!(registry::lookup(Registry::Npm, "broken").await.is_err());
    let found = registry::lookup(Registry::Npm, "pino").await?.unwrap();
    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/pinojs/pino"));
    Ok(())
}

/// PyPI, crates.io and Packagist list every release: numpy's PyPI answer is 3.8 MB.
#[laravel::test]
async fn a_popular_package_with_many_releases_is_read(_app: Application) -> laravel::Result<()> {
    let releases: serde_json::Map<String, Value> = (0..4000)
        .map(|n| (format!("1.{n}.0"), json!([{ "filename": "x".repeat(100) }])))
        .collect();
    let _http = client::fake().with(
        "pypi.org/pypi/numpy/json",
        json!({ "info": { "project_urls": { "Source": "https://github.com/numpy/numpy" } }, "releases": releases }),
    );

    let found = registry::lookup(Registry::PyPi, "numpy").await?.unwrap();
    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/numpy/numpy"));
    Ok(())
}

#[laravel::test]
async fn a_go_module_on_github_needs_no_request(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let found = registry::lookup(Registry::Go, "github.com/gin-gonic/gin")
        .await?
        .unwrap();

    assert_eq!(found.repo_url.as_deref(), Some("https://github.com/gin-gonic/gin"));
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = remote_only)]
async fn lookup_does_not_follow_a_redirect_to_a_private_address(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(
        "registry.npmjs.org/*",
        client::response()
            .status(302)
            .header("location", "http://169.254.169.254/"),
    );

    let error = registry::lookup(Registry::Npm, "pino")
        .await
        .expect_err("a private address");
    assert!(error.to_string().contains("private or local"), "{error}");
    Ok(())
}

/// npm's `/latest`, RubyGems and the Go proxy answer with one version; PyPI, crates.io and
/// Packagist with every release.
#[laravel::test]
async fn each_registry_has_a_cap_for_its_kind_of_answer(_app: Application) -> laravel::Result<()> {
    let padding = "x".repeat(600_000);
    let _http = client::fake()
        .with(
            "registry.npmjs.org/*",
            format!(r#"{{"repository": "github:a/b", "readme": "{padding}"}}"#),
        )
        .with(
            "pypi.org/*",
            format!(
                r#"{{"info": {{"project_urls": {{"Source": "https://github.com/a/b"}}}}, "releases": "{padding}"}}"#
            ),
        );
    assert!(registry::lookup(Registry::Npm, "widget").await.is_err());
    assert!(registry::lookup(Registry::PyPi, "widget").await?.is_some());
    Ok(())
}
