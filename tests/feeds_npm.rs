use std::time::Duration;

use app::catalogue::packages;
use app::feeds::npm::Npm;
use app::feeds::{Feed, Limits, Release};
use app::models::{Library, LibraryState};
use laravel::http::client::{self, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

const CHANGES: &str = include_str!("fixtures/feeds/npm-changes.json");
const ROOT: &str = include_str!("fixtures/feeds/npm-root.json");

const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

fn app() -> Application {
    app::testing::configure().create()
}

async fn follow(package: &str) -> laravel::Result<()> {
    let slug = format!("/test/{}", package.replace(['@', '/', '.'], "-"));
    let library = create!(Library::factory() {
        repo_url: format!("file:///nowhere{slug}"),
        slug: slug,
        state: LibraryState::Active,
    })
    .await?;
    packages::record(library.id, "npm", package).await
}

fn url(since: u64) -> String {
    format!("replicate.npmjs.com/registry/_changes?since={since}&limit=1000")
}

/// A full page: `seq` 1 to 1000, naming `p1` to `p1000`.
fn full_page() -> serde_json::Value {
    let results: Vec<_> = (1..=1000)
        .map(|seq| json!({"seq": seq, "id": format!("p{seq}")}))
        .collect();
    json!({"results": results, "last_seq": 1000})
}

fn release(name: &str, seq: u64) -> Release {
    Release {
        registry: "npm",
        name: name.to_owned(),
        version: format!("@{seq}"),
    }
}

#[laravel::test(app = app)]
async fn the_first_run_stores_the_update_seq_and_emits_nothing(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("replicate.npmjs.com/registry/", ROOT);

    let pulled = Npm.pull(None, None, &LIMITS).await?;

    assert_eq!(pulled.cursor, "156809692");
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = app)]
async fn only_followed_packages_are_emitted(_app: Application) -> laravel::Result<()> {
    follow("edgepress").await?;
    follow("@walde.ai/cli").await?;
    let _http = client::fake().with(&url(156808692), CHANGES);

    let pulled = Npm.pull(Some("156808692"), None, &LIMITS).await?;

    assert_eq!(
        pulled.releases,
        [release("@walde.ai/cli", 156808700), release("edgepress", 156808708)]
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn cursor_is_last_seq_and_a_time_limited_run_resumes(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(&url(0), |_: &Request| {
            std::thread::sleep(Duration::from_millis(1100));
            full_page()
        })
        .with(&url(1000), json!({"results": [], "last_seq": 1000}));
    let limits = Limits {
        max_seconds: 1,
        ..LIMITS
    };

    let first = Npm.pull(Some("0"), None, &limits).await?;

    assert_eq!(first.cursor, "1000");
    assert!(!first.caught_up);
    http.assert_sent_count(1);

    let second = Npm.pull(Some(&first.cursor), None, &limits).await?;

    assert!(second.caught_up);
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test(app = app)]
async fn pages_are_read_until_a_short_one_and_a_name_is_emitted_once(_app: Application) -> laravel::Result<()> {
    follow("p7").await?;
    let http = client::fake().with(&url(0), full_page()).with(
        &url(1000),
        json!({"results": [{"seq": 1001, "id": "p7"}], "last_seq": 1001}),
    );

    let pulled = Npm.pull(Some("0"), None, &LIMITS).await?;

    assert_eq!(pulled.releases, [release("p7", 7)]);
    assert_eq!(pulled.cursor, "1001");
    assert!(pulled.caught_up);
    http.assert_sent_count(2);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_full_event_list_stops_before_the_next_change(_app: Application) -> laravel::Result<()> {
    follow("p2").await?;
    follow("p5").await?;
    let _http = client::fake().with(&url(0), full_page());
    let limits = Limits {
        max_events: 1,
        ..LIMITS
    };

    let pulled = Npm.pull(Some("0"), None, &limits).await?;

    assert_eq!(pulled.releases, [release("p2", 2)]);
    assert_eq!(pulled.cursor, "2");
    assert!(!pulled.caught_up);
    Ok(())
}

#[laravel::test(app = app)]
async fn an_empty_page_is_caught_up(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(&url(5), json!({"results": [], "last_seq": 5}));

    let pulled = Npm.pull(Some("5"), None, &LIMITS).await?;

    assert!(pulled.releases.is_empty());
    assert_eq!(pulled.cursor, "5");
    assert!(pulled.caught_up);
    Ok(())
}

#[laravel::test(app = app)]
async fn an_error_keeps_the_pages_already_read(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with(&url(0), full_page()).with(&url(1000), 429);

    let pulled = Npm.pull(Some("0"), None, &LIMITS).await?;

    assert_eq!(pulled.cursor, "1000");
    assert!(!pulled.caught_up);
    // With nothing read, it is an error, which `run_feed` backs off.
    let error = Npm.pull(Some("1000"), None, &LIMITS).await.expect_err("429");
    assert!(error.to_string().contains("429"), "{error}");
    Ok(())
}
