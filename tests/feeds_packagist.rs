use app::feeds::packagist::Packagist;
use app::feeds::{Feed, Limits, Pulled, Release};
use laravel::http::client;
use laravel::testing::prelude::*;

const CHANGES: &str = include_str!("fixtures/feeds/packagist-changes.json");
/// The 400 answer to a request without `since`.
const FIRST: &str = include_str!("fixtures/feeds/packagist-first.json");

const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

async fn pull_since(cursor: &str, body: &str, limits: Limits) -> laravel::Result<Pulled> {
    let _http = client::fake().with(&format!("packagist.org/metadata/changes.json?since={cursor}"), body);
    Packagist.pull(Some(cursor), None, &limits).await
}

fn release(name: &str, time: u64) -> Release {
    Release {
        registry: "packagist",
        name: name.to_owned(),
        version: format!("@{time}"),
    }
}

#[laravel::test]
async fn first_run_stores_now_and_emits_nothing(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "packagist.org/metadata/changes.json",
        client::response().status(400).body(FIRST),
    );

    let pulled = Packagist.pull(None, None, &LIMITS).await?;

    assert_eq!(pulled.cursor, "17986599910011");
    assert!(pulled.releases.is_empty());
    assert!(pulled.caught_up);
    http.assert_sent(|request| request.url() == "https://packagist.org/metadata/changes.json");
    Ok(())
}

#[laravel::test]
async fn update_actions_become_releases_and_cursor_is_the_answer_timestamp(_app: Application) -> laravel::Result<()> {
    let pulled = pull_since("17986596960011", CHANGES, LIMITS).await?;

    assert_eq!(pulled.cursor, "17986599960011");
    assert!(pulled.caught_up);
    assert_eq!(pulled.releases.len(), 40);
    // A `~dev` action is the package's too.
    assert_eq!(pulled.releases[0], release("craftcms/cms", 1798659698));
    assert_eq!(pulled.releases[21], release("public-ai/installer", 1798659749));
    assert_eq!(pulled.releases[22], release("public-ai/installer", 1798659749));
    assert_eq!(pulled.releases[39], release("panelume/starter", 1798659811));
    assert!(pulled.releases.iter().all(|release| !release.name.contains('~')));
    Ok(())
}

#[laravel::test]
async fn delete_is_ignored(_app: Application) -> laravel::Result<()> {
    let body = r#"{"actions":[
        {"type":"delete","package":"a/gone","time":1},
        {"type":"resync","package":"*","time":2},
        {"type":"update","package":"a/kept","time":3}
    ],"timestamp":40000}"#;

    let pulled = pull_since("1", body, LIMITS).await?;

    assert_eq!(pulled.releases, [release("a/kept", 3)]);
    assert_eq!(pulled.cursor, "40000");
    Ok(())
}

#[laravel::test]
async fn a_429_is_an_error_and_keeps_the_cursor(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("packagist.org/*", 429);

    // An error is what keeps the stored cursor: `run_feed` writes only what a pull returns.
    let error = Packagist
        .pull(Some("17986596960011"), None, &LIMITS)
        .await
        .expect_err("429");
    assert!(error.to_string().contains("429"), "{error}");
    assert!(Packagist.pull(None, None, &LIMITS).await.is_err());
    Ok(())
}

#[laravel::test]
async fn a_cut_pull_ends_with_a_whole_second_and_resumes_after_it(_app: Application) -> laravel::Result<()> {
    let body = r#"{"actions":[
        {"type":"update","package":"a/one","time":1},
        {"type":"update","package":"a/two","time":2},
        {"type":"update","package":"a/three","time":2},
        {"type":"update","package":"a/four","time":3}
    ],"timestamp":40000}"#;

    let pulled = pull_since(
        "1",
        body,
        Limits {
            max_events: 2,
            ..LIMITS
        },
    )
    .await?;

    assert_eq!(
        pulled.releases,
        [release("a/one", 1), release("a/two", 2), release("a/three", 2)]
    );
    assert_eq!(pulled.cursor, "29999");
    assert!(!pulled.caught_up);
    Ok(())
}

#[laravel::test]
async fn a_resync_action_is_a_gap(_app: Application) -> laravel::Result<()> {
    let resync = r#"{"actions":[{"type":"resync","package":"*","time":2}],"timestamp":40000}"#;
    assert!(pull_since("1", resync, LIMITS).await?.gap);
    assert!(!pull_since("17986596960011", CHANGES, LIMITS).await?.gap);
    Ok(())
}
