mod support;

use app::console;
use app::models::{Candidate, CandidateStatus, FeedCursor, Library, LibraryState, LibraryVersion, VersionState};
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// Every switch off, with what each entry would otherwise act on.
fn off() -> Application {
    app::testing::configure().with_env("GITHUB_TOKEN", "t").create()
}

fn feeds_on() -> Application {
    app::testing::configure()
        .with_envs([("CATALOGUE_FEEDS", "true"), ("GITHUB_TOKEN", "t")])
        .create()
}

/// A finalized GitHub library shipping the gem `demo`.
async fn indexed() -> laravel::Result<LibraryVersion> {
    let library = create!(Library::factory() {
        slug: "/acme/demo",
        repo_url: "https://github.com/acme/demo",
        state: LibraryState::Active,
    })
    .await?;
    db::query!("INSERT INTO library_packages (library_id, registry, name) VALUES ({library.id}, 'rubygems', 'demo')")
        .insert()
        .await?;
    let mut version = create!(LibraryVersion::factory() { library: &library }).await?;
    update!(version {
        state: VersionState::Finalized,
        commit_sha: Some("1111111111111111111111111111111111111111".to_owned())
    })
    .await?;
    Ok(version)
}

/// A gem release of `demo` after the place already read.
async fn released() -> laravel::Result<HttpFake> {
    db::query!("INSERT INTO feed_cursors (feed, cursor, failures, updated_at) VALUES ('rubygems', '0', 0, now())")
        .insert()
        .await?;
    let body = "demo 2.0 aaaa\n";
    Ok(client::fake().with("rubygems.org/versions", move |request: &Request| {
        match request.method() == "HEAD" {
            true => client::response().header("content-length", &body.len().to_string()),
            false => client::response().status(206).body(body),
        }
    }))
}

#[laravel::test]
async fn the_four_entries_are_scheduled(app: Application) -> laravel::Result<()> {
    let listed = app.command("schedule:list --json").await;
    listed.assert_successful();
    let tasks: Vec<Value> = serde_json::from_str(listed.output().trim())?;
    // `schedule:list` does not show an overlap guard, so that is read where it is declared.
    let source = include_str!("../src/console/mod.rs");

    for (name, expression, guard) in [
        ("catalogue-discover", "30 2 * * 1", "6.hours()"),
        ("catalogue-drain", "*/10 * * * *", "30.minutes()"),
        ("feeds-pull", "*/15 * * * *", "2.hours()"),
        ("heads-scan", "10 4 * * *", "6.hours()"),
    ] {
        let task = tasks.iter().find(|task| task["description"] == name).expect(name);
        assert_eq!(task["expression"], expression, "{name}");
        assert_eq!(task["on_one_server"], json!(true), "{name}");
        let declared = source
            .split("schedule\n")
            .find(|entry| entry.contains(&format!(".name(\"{name}\")")))
            .expect(name);
        assert!(
            declared.contains(&format!(".without_overlapping_for({guard})")),
            "{name}"
        );
    }
    Ok(())
}

#[laravel::test(app = off)]
async fn entries_do_nothing_while_off(_app: Application) -> laravel::Result<()> {
    let version = indexed().await?;
    db::query!(
        "INSERT INTO catalogue_candidates (repo, registries, license, stars, sort_key, status, decided_at)
         VALUES ('acme/widget', '[]', 'MIT', 100, 1, 'found', now())"
    )
    .insert()
    .await?;
    let http = client::fake();

    console::discover_catalogue().await?;
    console::drain_catalogue().await?;
    console::pull_feeds().await?;
    console::scan_heads().await?;

    http.assert_nothing_sent();
    let candidate = Candidate::query().first_or_fail().await?;
    assert_eq!(candidate.status, CandidateStatus::Found);
    assert_eq!(FeedCursor::query().count().await?, 0);
    assert!(LibraryVersion::find_or_fail(version.id).await?.scanned_at.is_none());
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn the_heads_entry_scans_while_feeds_are_on(_app: Application) -> laravel::Result<()> {
    let version = indexed().await?;
    let http = client::fake().with("api.github.com/graphql", |_: &Request| json!({ "data": {} }));

    console::scan_heads().await?;

    http.assert_sent_count(1);
    assert!(LibraryVersion::find_or_fail(version.id).await?.scanned_at.is_some());
    Ok(())
}

#[laravel::test]
async fn catalogue_feeds_dry_run_prints_a_table(app: Application) -> laravel::Result<()> {
    indexed().await?;
    let _http = released().await?;

    app.command("catalogue:feeds --dry-run --feed rubygems")
        .await
        .assert_successful()
        .assert_output_contains("matched")
        .assert_output_contains("started")
        .assert_output_contains("rubygems");

    let cursor = FeedCursor::first_where(FeedCursor::feed.eq("rubygems")).await?;
    assert_eq!(cursor.and_then(|row| row.cursor).as_deref(), Some("0"));
    Ok(())
}

#[laravel::test]
async fn catalogue_feeds_says_it_is_off_and_refuses_an_unknown_feed(app: Application) {
    app.command("catalogue:feeds")
        .await
        .assert_successful()
        .assert_output_contains("CATALOGUE_FEEDS is off");
    let _ = app.command("catalogue:feeds --feed nonsense").await.assert_failed();
}

#[laravel::test]
async fn the_report_shows_the_last_discovery(app: Application) -> laravel::Result<()> {
    let report = json!({
        "added": ["acme/widget"], "skipped": [["acme/forked", "a fork"]],
        "tokens_week": 5, "tokens_budget": 10, "stopped": null,
        "short_rankings": [], "unmarked": null,
    })
    .to_string();
    db::query!(
        "INSERT INTO feed_cursors (feed, cursor, failures, updated_at) VALUES ('report:discover', {report}, 0, now())"
    )
    .insert()
    .await?;

    app.command("catalogue:report --day 2026-12-30")
        .await
        .assert_successful()
        .assert_output_contains("Last discovery")
        .assert_output_contains("added acme/widget")
        .assert_output_contains("skipped, a fork: 1");
    Ok(())
}
