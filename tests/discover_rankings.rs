use app::seed::rankings::{self, Candidate, PageCursor, RegistryRank, WEIGHTS};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;

const ORDER: &str = include_str!("fixtures/discover/expected-order.json");

/// The fixture page a request names; `[]` past the last. A fixture holds 10 rows, repeated here to
/// the 100 that say there is a next page, as the oracle's generator read them.
fn page(request: &Request) -> String {
    let url = request.url();
    let registry = [
        ("npmjs.org", "npm"),
        ("pypi.org", "pypi"),
        ("crates.io", "crates"),
        ("packagist.org", "packagist"),
        ("repo1.maven.org", "maven"),
        ("proxy.golang.org", "go"),
        ("rubygems.org", "rubygems"),
    ]
    .into_iter()
    .find(|(host, _)| url.contains(&format!("/registries/{host}/")))
    .expect("a registry")
    .1;
    let query = |key: &str| {
        url.split(['?', '&'])
            .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
            .expect(key)
    };
    let path = format!(
        "{}/tests/fixtures/discover/ecosystems-{registry}-{}-{}.json",
        env!("CARGO_MANIFEST_DIR"),
        query("sort"),
        query("page"),
    );
    let Ok(body) = std::fs::read_to_string(path) else {
        return "[]".to_owned();
    };
    let rows: Vec<serde_json::Value> = serde_json::from_str(&body).expect("a fixture page");
    serde_json::to_string(&rows.iter().cycle().take(100).collect::<Vec<_>>()).expect("JSON")
}

#[laravel::test]
async fn order_matches_the_python_generator(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("packages.ecosyste.ms/*", |request: &Request| page(request));

    // Together: each waits a second before every page.
    let read = async |registry| rankings::rankings(registry, 4, &mut PageCursor::default()).await;
    let [npm, pypi, crates, packagist, maven, go, rubygems] = WEIGHTS.map(|(registry, _)| registry);
    let rows = tokio::try_join!(
        read(npm),
        read(pypi),
        read(crates),
        read(packagist),
        read(maven),
        read(go),
        read(rubygems),
    )?;
    let per_registry = vec![
        (npm, rows.0),
        (pypi, rows.1),
        (crates, rows.2),
        (packagist, rows.3),
        (maven, rows.4),
        (go, rows.5),
        (rubygems, rows.6),
    ];

    let mut order = String::new();
    for ranked in rankings::interleave(per_registry) {
        order += &serde_json::to_string(&ranked)?;
        order.push('\n');
    }
    assert_eq!(order, ORDER);
    http.assert_sent(|request| {
        request.url()
            == "https://packages.ecosyste.ms/api/v1/registries/npmjs.org/packages?sort=downloads&order=desc&per_page=100&page=4"
            && request.header("accept-encoding") == Some("gzip")
    });
    Ok(())
}

#[test]
fn github_repo_table() {
    for (link, repo) in [
        ("git+https://github.com/Acme/Widget.git#main", Some("acme/widget")),
        ("git@github.com:acme/widget", Some("acme/widget")),
        ("https://www.github.com/acme/widget/tree/main", Some("acme/widget")),
        ("github:acme/widget.js", Some("acme/widget.js")),
        ("https://github.com/sponsors/acme", None),
        ("https://notgithub.com/acme/widget", None),
        ("https://gitlab.com/acme/widget", None),
    ] {
        assert_eq!(rankings::github_repo(link).as_deref(), repo, "{link}");
    }
}

#[test]
fn merge_takes_the_best_place_and_fills_only_blanks() {
    let candidate = |name: &str, repository_url: Option<&str>, homepage: Option<&str>| Candidate {
        name: name.to_owned(),
        repository_url: repository_url.map(str::to_owned),
        homepage: homepage.map(str::to_owned),
    };
    let merged = rankings::merge(vec![
        vec![candidate("a", Some("first"), Some("")), candidate("b", None, None)],
        vec![candidate("c", None, None), candidate("A", Some("second"), Some("home"))],
    ]);

    assert_eq!(
        merged,
        [
            candidate("a", Some("first"), Some("home")),
            candidate("c", None, None),
            candidate("b", None, None),
        ]
    );
}

#[test]
fn a_registry_that_runs_out_leaves_its_places_to_the_others() {
    let row = |repo: &str, rank| (repo.to_owned(), format!("p{rank}"), rank);
    let order = rankings::interleave(vec![
        ("npm", vec![row("a/x", 1), row("a/y", 2), row("a/w", 3)]),
        ("rubygems", vec![row("a/z", 1), row("a/x", 2)]),
    ]);

    let repos: Vec<&str> = order.iter().map(|ranked| ranked.repo.as_str()).collect();
    assert_eq!(repos, ["a/x", "a/y", "a/w", "a/z"]);
    let rank = |registry: &str, rank| RegistryRank {
        registry: registry.to_owned(),
        name: format!("p{rank}"),
        rank,
    };
    assert_eq!(order[0].registries, [rank("npm", 1), rank("rubygems", 2)]);
}

#[laravel::test]
async fn ecosystems_pages_are_read_one_at_a_time(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("packages.ecosyste.ms/*", |request: &Request| page(request));
    let mut cursor = PageCursor::default();

    let rows = rankings::rankings("maven", 3, &mut cursor).await?;

    assert!(!rows.is_empty());
    assert_eq!(cursor.peak_pages, 1);
    Ok(())
}

#[laravel::test]
async fn a_stopped_ranking_resumes_at_the_stored_page(_app: Application) -> laravel::Result<()> {
    let mut cursor = PageCursor::default();
    let failing = client::fake().with("packages.ecosyste.ms/*", |request: &Request| {
        match request.url().ends_with("&page=2") {
            true => client::response().status(503),
            false => client::response().body(page(request)),
        }
    });
    let error = rankings::rankings("maven", 3, &mut cursor)
        .await
        .expect_err("page 2 fails");
    assert!(error.to_string().contains("503"), "{error}");
    drop(failing);

    // As `feed_cursors` would keep it.
    let mut cursor: PageCursor = serde_json::from_str(&serde_json::to_string(&cursor)?)?;
    let http = client::fake().with("packages.ecosyste.ms/*", |request: &Request| page(request));
    let resumed = rankings::rankings("maven", 3, &mut cursor).await?;
    http.assert_not_sent(|request| request.url().ends_with("&page=1"));

    assert_eq!(
        resumed,
        rankings::rankings("maven", 3, &mut PageCursor::default()).await?
    );
    Ok(())
}

#[laravel::test]
async fn a_gzipped_page_is_decompressed(_app: Application) -> laravel::Result<()> {
    let json = br#"[{"name":"w","repository_url":"https://github.com/acme/widget","homepage":null}]"#;
    let mut body = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    body.extend(miniz_oxide::deflate::compress_to_vec(json, 6));
    body.extend([0; 8]);
    let _http = client::fake().with("packages.ecosyste.ms/*", client::response().body(body));

    let rows = rankings::rankings("maven", 1, &mut PageCursor::default()).await?;

    assert_eq!(rows, [("acme/widget".to_owned(), "w".to_owned(), 1)]);
    Ok(())
}
