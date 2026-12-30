mod support;

use app::catalogue::counters::{self, Counter};
use app::ingest::refresh::{self, Checked};
use app::ingest::{host, register};
use app::models::{Library, LibraryKind, LibraryVersion};
use app::workflows::IndexLibraryVersion;
use laravel::db;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::time::civil::date;
use support::fake_embeddings;
use support::git::Repo;

fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

async fn counted(name: &str) -> laravel::Result<u64> {
    Ok(counters::day(laravel::time::today())
        .await?
        .get(name)
        .copied()
        .unwrap_or(0))
}

#[laravel::test]
async fn check_counts_a_remote_check_and_a_started_run(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide explains how routes reach handlers.\n",
    )]);
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    let version = LibraryVersion::find_or_fail(registered.version.id).await?;
    let library = Library::find_or_fail(version.library_id).await?;

    repo.advance(&[(
        "docs/guide.md",
        "# Guide\n\nRoutes now reach their handlers directly.\n",
    )]);
    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Started);
    assert_eq!((counted("remote_check").await?, counted("refresh_run").await?), (1, 1));

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Unchanged);
    assert_eq!((counted("remote_check").await?, counted("refresh_run").await?), (2, 1));
    Ok(())
}

#[laravel::test]
async fn github_request_counts_one_api_call(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("api.github.com/repos/*", client::response().body("{}"));
    host::metadata("https://github.com/acme/demo").await?;
    assert_eq!(counted("github_api").await?, 1);
    host::survey("https://github.com/acme/demo").await?;
    assert_eq!(counted("github_api").await?, 1, "a survey writes nothing");
    Ok(())
}

#[laravel::test]
async fn a_counter_that_cannot_be_written_is_not_an_error(_app: Application) -> laravel::Result<()> {
    db::query!("ALTER TABLE catalogue_counters RENAME TO gone")
        .statement()
        .await?;
    counters::count(Counter::FeedPull, 1).await;
    Ok(())
}

#[laravel::test]
async fn report_ratio(app: Application) -> laravel::Result<()> {
    let (after, before) = (date(2026, 12, 30), date(2026, 12, 29));
    for (day, name, count) in [
        (after, "remote_check", 20_i64),
        (before, "remote_check", 100),
        (after, "feed_pull", 3),
    ] {
        db::query!("INSERT INTO catalogue_counters (day, name, count) VALUES ({day}, {name}, {count})")
            .insert()
            .await?;
    }
    app.command("catalogue:report --day 2026-12-30 --vs 2026-12-29")
        .await
        .assert_successful()
        .assert_output_contains("│ remote_check   ┆ 20         ┆ 100        ┆ 0.20  │");
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn a_run_that_is_still_live_is_counted_once(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[("docs/guide.md", "# Guide\n")]);
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    let library = Library::find_or_fail(registered.version.library_id).await?;

    for _ in 0..2 {
        assert_eq!(
            refresh::check(&registered.version, &library, false).await?,
            Checked::Started
        );
    }

    assert_eq!((counted("remote_check").await?, counted("refresh_run").await?), (2, 1));
    Ok(())
}
