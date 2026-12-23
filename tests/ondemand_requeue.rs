use app::models::{Library, LibraryOrigin, LibraryVersion, VersionState};
use app::ondemand::requeue;
use app::ondemand::status::{self, Status};
use app::workflows::IndexLibraryVersion;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// Starts stay in the `jobs` table, so a started run stays live and holds its unique key.
fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("ONDEMAND_STALE_MINUTES", "15")
        .create()
}

async fn version(origin: LibraryOrigin, state: VersionState) -> laravel::Result<(String, u64)> {
    let library = create!(Library::factory() { origin }).await?;
    let version = create!(LibraryVersion::factory() { library: &library, state }).await?;
    Ok((library.slug, version.id))
}

#[laravel::test(app = database_queue)]
async fn a_lost_run_is_started_again(app: Application) -> laravel::Result<()> {
    let (slug, _) = version(LibraryOrigin::OnDemand, VersionState::Indexing).await?;
    app.travel(20.minutes());

    assert_eq!(requeue::requeue_stalled().await?, 1);
    app.assert_database_count("jobs", 1).await;

    app.travel_back();
    app.travel(50.minutes());
    assert!(
        matches!(status::status_of(&slug).await?, Some(Status::Pending { .. })),
        "the restart gave the new run a full window"
    );
    assert_eq!(requeue::requeue_stalled().await?, 0, "the new run is live");
    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn a_live_run_is_left_alone(app: Application) -> laravel::Result<()> {
    let (_, id) = version(LibraryOrigin::OnDemand, VersionState::Indexing).await?;
    IndexLibraryVersion::new(id)
        .start()
        .unique(format!("index.{id}"))
        .await?;
    app.travel(20.minutes());

    assert_eq!(requeue::requeue_stalled().await?, 0);
    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn a_fresh_queued_version_is_left_alone(app: Application) -> laravel::Result<()> {
    version(LibraryOrigin::OnDemand, VersionState::Queued).await?;
    app.travel(10.minutes());

    assert_eq!(requeue::requeue_stalled().await?, 0);
    app.assert_database_count("jobs", 0).await;
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn operator_libraries_are_ignored(app: Application) -> laravel::Result<()> {
    version(LibraryOrigin::Operator, VersionState::Queued).await?;
    version(LibraryOrigin::OnDemand, VersionState::Error).await?;
    app.travel(20.minutes());

    assert_eq!(requeue::requeue_stalled().await?, 0);
    app.assert_database_count("jobs", 0).await;
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn a_long_stalled_version_stops_saying_ask_again_in_15(app: Application) -> laravel::Result<()> {
    let (slug, _) = version(LibraryOrigin::OnDemand, VersionState::Queued).await?;
    app.travel(44.minutes());
    assert!(matches!(status::status_of(&slug).await?, Some(Status::Pending { .. })));

    app.travel_back();
    app.travel(46.minutes());
    assert_eq!(
        status::status_of(&slug).await?,
        Some(Status::Failed {
            reason: "the indexer is not running".to_owned(),
            retry_in_seconds: 900,
        })
    );
    Ok(())
}

#[laravel::test]
async fn the_schedule_has_the_task(app: Application) {
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("ondemand-requeue")
        .assert_output_contains("*/5 * * * *")
        .assert_output_contains("workflow:recover");
}
