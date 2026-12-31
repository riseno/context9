use std::time::Duration;

use app::catalogue::packages;
use app::feeds::conditional::Conditional;
use app::feeds::{Feed, FeedState, Limits, Pulled, Release};
use laravel::db;
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;

const SERDE: &str = include_str!("fixtures/feeds/crates-sparse-serde");
const JUNIT: &str = include_str!("fixtures/feeds/maven-metadata.xml");
const SERDE_URL: &str = "https://index.crates.io/se/rd/serde";
const ETAG: &str = "\"f6430b16562da0306dc1a37b4e740359\"";

const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};

async fn follow(registry: &str, names: &[&str]) -> laravel::Result<()> {
    let library = app::models::Library::factory().create().await?;
    for name in names {
        packages::record(library.id, registry, name).await?;
    }
    Ok(())
}

async fn store(states: &[FeedState]) -> laravel::Result<()> {
    for FeedState { feed, cursor, etag } in states {
        let (cursor, etag) = (cursor.as_deref(), etag.as_deref());
        db::query!(
            "INSERT INTO feed_cursors (feed, cursor, etag, failures, updated_at)
             VALUES ({feed}, {cursor}, {etag}, 0, now() - interval '1 day')
             ON CONFLICT (feed) DO UPDATE SET cursor = excluded.cursor, etag = excluded.etag, updated_at = excluded.updated_at"
        )
        .insert()
        .await?;
    }
    Ok(())
}

fn state(feed: &str, cursor: Option<&str>, etag: Option<&str>) -> FeedState {
    FeedState {
        feed: feed.to_owned(),
        cursor: cursor.map(str::to_owned),
        etag: etag.map(str::to_owned),
    }
}

fn serde_release(version: &str) -> Release {
    Release {
        registry: "crates",
        name: "serde".to_owned(),
        version: version.to_owned(),
    }
}

async fn pull(feed: Conditional, limits: Limits) -> laravel::Result<Pulled> {
    feed.pull(None, None, &limits).await
}

fn index(version: &str) -> String {
    format!("{{\"name\":\"x\",\"vers\":\"{version}\",\"yanked\":false}}\n")
}

#[laravel::test]
async fn a_304_emits_nothing_and_costs_no_parse(_app: Application) -> laravel::Result<()> {
    follow("crates", &["serde"]).await?;
    let stored = state("crates:serde", Some("1.0.230"), Some(ETAG));
    store(std::slice::from_ref(&stored)).await?;
    let http = client::fake().with(SERDE_URL, client::response().status(304).body("not an index"));

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert!(pulled.releases.is_empty());
    assert_eq!(pulled.states, [stored]);
    assert!(pulled.caught_up);
    http.assert_sent(|request| request.header("if-none-match") == Some(ETAG));
    Ok(())
}

#[laravel::test]
async fn a_200_with_a_new_newest_version_emits_once(_app: Application) -> laravel::Result<()> {
    follow("crates", &["serde"]).await?;
    let _http = client::fake().with(SERDE_URL, client::response().header("etag", ETAG).body(SERDE));

    // The first visit only records where the package stands.
    let first = pull(Conditional::CRATES, LIMITS).await?;
    assert!(first.releases.is_empty());
    assert_eq!(first.states, [state("crates:serde", Some("1.0.230"), Some(ETAG))]);

    store(&[state("crates:serde", Some("1.0.229"), None)]).await?;
    let second = pull(Conditional::CRATES, LIMITS).await?;
    assert_eq!(second.releases, [serde_release("1.0.230")]);

    store(&second.states).await?;
    assert!(pull(Conditional::CRATES, LIMITS).await?.releases.is_empty());
    Ok(())
}

#[laravel::test]
async fn a_yanked_line_is_not_the_newest_version(_app: Application) -> laravel::Result<()> {
    follow("crates", &["serde"]).await?;
    store(&[state("crates:serde", Some("1.0.0"), None)]).await?;
    let body = format!("{}{}", index("1.0.1"), index("1.0.2").replace("false", "true"));
    let _http = client::fake().with(SERDE_URL, body.as_str());

    assert_eq!(
        pull(Conditional::CRATES, LIMITS).await?.releases,
        [serde_release("1.0.1")]
    );
    Ok(())
}

#[laravel::test]
async fn maven_reads_latest_and_else_the_last_version(_app: Application) -> laravel::Result<()> {
    follow("maven", &["junit:junit", "org.slf4j:slf4j-api"]).await?;
    store(&[
        state("maven:junit:junit", Some("4.13.1"), None),
        state("maven:org.slf4j:slf4j-api", Some("1"), None),
    ])
    .await?;
    let without_latest =
        "<metadata><versioning><versions><version>2</version><version>3</version></versions></versioning></metadata>";
    let _http = client::fake()
        .with("https://repo1.maven.org/maven2/junit/junit/maven-metadata.xml", JUNIT)
        .with(
            "https://repo1.maven.org/maven2/org/slf4j/slf4j-api/maven-metadata.xml",
            without_latest,
        );

    let mut releases = pull(Conditional::MAVEN, LIMITS).await?.releases;
    releases.sort_by(|a, b| a.name.cmp(&b.name));

    let release = |name: &str, version: &str| Release {
        registry: "maven",
        name: name.to_owned(),
        version: version.to_owned(),
    };
    assert_eq!(
        releases,
        [release("junit:junit", "4.13.2"), release("org.slf4j:slf4j-api", "3")]
    );
    Ok(())
}

#[laravel::test]
async fn sparse_index_paths(_app: Application) -> laravel::Result<()> {
    follow("crates", &["a", "ab", "abc", "Serde"]).await?;
    let http = client::fake().with("index.crates.io/*", 404);

    pull(Conditional::CRATES, LIMITS).await?;

    for path in ["1/a", "2/ab", "3/a/abc", "se/rd/serde"] {
        http.assert_sent(|request| request.url() == format!("https://index.crates.io/{path}"));
    }
    http.assert_sent_count(4);
    Ok(())
}

#[laravel::test]
async fn a_slow_registry_stops_the_slice_at_the_time_limit_and_resumes_after_it(
    _app: Application,
) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb", "cccc", "dddd"]).await?;
    let _http = client::fake().with("index.crates.io/*", |_: &Request| {
        std::thread::sleep(Duration::from_millis(600));
        client::response().body("{\"vers\":\"1.0.0\",\"yanked\":false}\n")
    });
    let limits = Limits {
        max_seconds: 1,
        ..LIMITS
    };
    let visited = |pulled: &Pulled| pulled.states.iter().map(|s| s.feed.clone()).collect::<Vec<_>>();

    let first = pull(Conditional::CRATES, limits).await?;
    assert_eq!(visited(&first), ["crates:aaaa", "crates:bbbb"]);
    assert!(!first.caught_up);

    store(&first.states).await?;
    let second = pull(Conditional::CRATES, limits).await?;
    assert_eq!(visited(&second), ["crates:cccc", "crates:dddd"]);
    Ok(())
}

#[laravel::test]
async fn max_events_ends_the_slice_at_the_last_release_returned(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb"]).await?;
    store(&[
        state("crates:aaaa", Some("0.1.0"), None),
        state("crates:bbbb", Some("0.1.0"), None),
    ])
    .await?;
    let body = index("1.0.0");
    let _http = client::fake().with("index.crates.io/*", body.as_str());

    let pulled = pull(
        Conditional::CRATES,
        Limits {
            max_events: 1,
            ..LIMITS
        },
    )
    .await?;

    assert_eq!(pulled.releases.len(), 1);
    assert_eq!(pulled.states.len(), 1);
    assert!(!pulled.caught_up);
    Ok(())
}

#[laravel::test]
async fn a_failing_package_is_put_back_without_stopping_the_others(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "gone", "zzzz"]).await?;
    store(&[state("crates:aaaa", Some("0.1.0"), Some(ETAG))]).await?;
    let body = index("1.0.0");
    let _http = client::fake()
        .with("index.crates.io/aa/aa/aaaa", 503)
        .with("index.crates.io/go/ne/gone", 404)
        .with("index.crates.io/zz/zz/zzzz", body.as_str());

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert!(pulled.states.contains(&state("crates:aaaa", Some("0.1.0"), Some(ETAG))));
    assert!(pulled.states.contains(&state("crates:gone", None, None)));
    assert!(pulled.states.contains(&state("crates:zzzz", Some("1.0.0"), None)));
    Ok(())
}

#[laravel::test]
async fn a_registry_that_answers_nothing_is_an_error(_app: Application) -> laravel::Result<()> {
    follow("crates", &["a", "b", "c", "d", "e", "f", "g"]).await?;
    let http = client::fake().with("index.crates.io/*", 503);

    let error = Conditional::CRATES.pull(None, None, &LIMITS).await.expect_err("503");

    assert!(error.to_string().contains("503"), "{error}");
    // It gives up rather than asking for every package.
    http.assert_sent_count(5);
    Ok(())
}

#[laravel::test]
async fn a_429_ends_the_slice_and_leaves_the_package_first_in_line(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb", "cccc"]).await?;
    let body = index("1.0.0");
    let http = client::fake()
        .with("index.crates.io/aa/aa/aaaa", body.as_str())
        .with("index.crates.io/*", 429);

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert_eq!(pulled.states, [state("crates:aaaa", Some("1.0.0"), None)]);
    assert!(!pulled.caught_up);
    http.assert_sent_count(2);

    store(&pulled.states).await?;
    let error = Conditional::CRATES.pull(None, None, &LIMITS).await.expect_err("429");
    assert!(error.to_string().contains("429"), "{error}");
    http.assert_sent_count(3);
    Ok(())
}

#[laravel::test]
async fn answers_that_will_not_change_do_not_hold_up_the_queue(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb", "cccc", "dddd", "eeee", "good"]).await?;
    let yanked = index("1.0.0").replace("false", "true");
    let body = index("2.0.0");
    let _http = client::fake()
        .with("index.crates.io/go/od/good", body.as_str())
        .with("index.crates.io/*", yanked.as_str());

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert_eq!(pulled.states.len(), 6);
    assert!(pulled.states.contains(&state("crates:good", Some("2.0.0"), None)));
    Ok(())
}

#[laravel::test]
async fn a_refused_package_alone_is_not_a_failed_pull(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb"]).await?;
    let body = index("1.0.0");
    let _http = client::fake()
        .with("index.crates.io/aa/aa/aaaa", 403)
        .with("index.crates.io/*", body.as_str());

    let limits = Limits {
        max_bytes: 10,
        ..LIMITS
    };
    let pulled = pull(Conditional::CRATES, limits).await?;

    // One forbidden, one over the cap.
    assert_eq!(
        pulled.states,
        [state("crates:aaaa", None, None), state("crates:bbbb", None, None)]
    );
    Ok(())
}

#[laravel::test]
async fn a_name_too_long_for_its_feed_row_is_not_asked_about(_app: Application) -> laravel::Result<()> {
    let long = "a".repeat(250);
    follow("crates", &[&long, "good"]).await?;
    let body = index("1.0.0");
    let http = client::fake().with("index.crates.io/*", body.as_str());

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert_eq!(pulled.states, [state("crates:good", Some("1.0.0"), None)]);
    assert!(pulled.caught_up);
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test]
async fn a_package_asked_in_the_last_20_hours_is_not_asked_again(_app: Application) -> laravel::Result<()> {
    follow("crates", &["aaaa", "bbbb"]).await?;
    store(&[
        state("crates:aaaa", Some("0.1.0"), None),
        state("crates:bbbb", Some("0.1.0"), None),
    ])
    .await?;
    db::query!("UPDATE feed_cursors SET updated_at = now() - interval '19 hours' WHERE feed = 'crates:aaaa'")
        .update()
        .await?;
    db::query!("UPDATE feed_cursors SET updated_at = now() - interval '21 hours' WHERE feed = 'crates:bbbb'")
        .update()
        .await?;
    let body = index("1.0.0");
    let http = client::fake().with("index.crates.io/*", body.as_str());

    let pulled = pull(Conditional::CRATES, LIMITS).await?;

    assert_eq!(pulled.states, [state("crates:bbbb", Some("1.0.0"), None)]);
    assert!(pulled.caught_up);
    http.assert_sent_count(1);
    Ok(())
}
