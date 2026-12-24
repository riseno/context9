//! The M4 review's deferred findings: m4 L3, L8, L9 and L10.

use app::models::{Library, LibraryOrigin, LibraryVersion, VersionState};
use app::retrieval::trust;
use app::workflows::{self, IndexLibraryVersion};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// m4 L3: one library removed mid-run left every later one unscored until the next day.
#[laravel::test]
async fn recompute_all_continues_past_a_failing_library(_app: Application) -> laravel::Result<()> {
    for slug in ["/acme/first", "/acme/middle", "/acme/last"] {
        create!(Library::factory() { slug, stars: 500 }).await?;
    }
    db::query!(
        "CREATE FUNCTION delete_middle() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN DELETE FROM libraries WHERE slug = '/acme/middle'; RETURN NULL; END $$"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TRIGGER delete_middle AFTER UPDATE ON libraries FOR EACH ROW
         WHEN (NEW.slug = '/acme/first') EXECUTE FUNCTION delete_middle()"
    )
    .statement()
    .await?;

    assert_eq!(trust::recompute_all().await?, 2);
    for slug in ["/acme/first", "/acme/last"] {
        let library = Library::first_where(Library::slug.eq(slug)).await?.expect(slug);
        assert!(library.trust_score.is_some(), "{slug} is scored");
    }
    Ok(())
}

/// Wake-up jobs stay in the `jobs` table.
fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

/// m4 L8: `workflow:recover` runs only once both index queues are idle, as it gives a run whose
/// wake-up is still queued a second advance (the framework's recover wakes every overdue run, and
/// has no per-queue option). When this second advance is gone after an upgrade, the gate can go.
#[laravel::test(app = database_queue)]
async fn recover_waits_for_idle_queues_as_it_doubles_a_queued_wake_up(app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
    let version = create!(LibraryVersion::factory() { library: &library, state: VersionState::Queued }).await?;
    IndexLibraryVersion::new(version.id)
        .start_once(LibraryOrigin::OnDemand)
        .await?;
    app.travel(10.minutes());
    assert!(!workflows::indexing_queue_idle().await?, "the gate holds recover back");

    app.command("workflow:recover").await.assert_successful();

    app.assert_database_count("jobs", 2).await;
    Ok(())
}
