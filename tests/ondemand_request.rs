use app::models::{Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::ondemand::status::{self, Status};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;

/// An on-demand `/acme/widget` whose default version is in `state` at `generation`.
async fn widget(state: VersionState, generation: i32, error: Option<&str>) -> laravel::Result<Library> {
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        title: "widget",
        origin: LibraryOrigin::OnDemand,
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state,
        generation,
        error: error.map(str::to_owned),
    })
    .await?;
    Ok(library)
}

#[laravel::test]
async fn ready_when_generation_is_positive(_app: Application) -> laravel::Result<()> {
    widget(VersionState::Finalized, 1, None).await?;
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}

#[laravel::test]
async fn a_failed_reindex_of_a_served_version_is_still_ready(_app: Application) -> laravel::Result<()> {
    widget(VersionState::Error, 2, Some("clone failed")).await?;
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}

#[laravel::test]
async fn pending_for_queued_and_indexing_with_a_shrinking_eta(app: Application) -> laravel::Result<()> {
    let library = widget(VersionState::Queued, 0, None).await?;
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 90 })
    );

    app.travel(60.seconds());
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 30 })
    );

    let mut version = library.versions().first_or_fail().await?;
    laravel::model::update!(version {
        state: VersionState::Indexing
    })
    .await?;
    app.travel(10.minutes());
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 15 })
    );
    Ok(())
}

fn retry_in_an_hour() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_RETRY_MINUTES", "60")
        .create()
}

#[laravel::test(app = retry_in_an_hour)]
async fn failed_until_the_retry_delay_then_retry_due(app: Application) -> laravel::Result<()> {
    widget(VersionState::Error, 0, Some("no documentation files found")).await?;

    app.travel(59.minutes());
    let Some(Status::Failed {
        reason,
        retry_in_seconds,
    }) = status::status_of("/acme/widget").await?
    else {
        panic!("expected Failed");
    };
    assert_eq!(reason, "no documentation files found");
    assert!((1..=60).contains(&retry_in_seconds), "{retry_in_seconds}");

    app.travel(2.minutes());
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::RetryDue));
    Ok(())
}

#[laravel::test]
async fn rejected_for_disallowed(_app: Application) -> laravel::Result<()> {
    let library = widget(
        VersionState::Error,
        0,
        Some("licence none is not an OSI-approved licence we index"),
    )
    .await?;
    let mut library = library;
    laravel::model::update!(library {
        state: LibraryState::Disallowed
    })
    .await?;

    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Rejected {
            reason: "licence none is not an OSI-approved licence we index".to_owned()
        })
    );
    Ok(())
}

#[laravel::test]
async fn none_for_an_unknown_slug(_app: Application) -> laravel::Result<()> {
    assert_eq!(status::status_of("/acme/nothing").await?, None);
    Ok(())
}

#[test]
fn texts_are_single_line_and_never_empty() {
    assert_eq!(
        status::pending_text("/acme/widget", 90),
        "/acme/widget is being indexed. This is not an error. Ask again in about 90 seconds with the same library ID; until then there is no documentation to return."
    );
    assert_eq!(
        status::failed_text("/acme/widget", "no documentation files found", 3540),
        "Indexing /acme/widget failed: no documentation files found. It will be tried again in about 59 minutes. This is not an error in your request."
    );
    assert_eq!(
        status::failed_text("/acme/widget", "x", 30),
        "Indexing /acme/widget failed: x. It will be tried again in about 1 minute. This is not an error in your request."
    );
    assert_eq!(
        status::rejected_text("/acme/widget", "not allowed"),
        "/acme/widget cannot be indexed: not allowed."
    );

    let hostile = format!("first line\nsecond\r\n\tthird {}", "x".repeat(5000));
    let reason = status::reason(Some(&hostile));
    assert!(reason.chars().count() <= 200, "{}", reason.len());
    assert!(reason.starts_with("first line second third x"), "{reason}");
    for text in [
        status::failed_text("/acme/widget", &reason, 60),
        status::rejected_text("/acme/widget", &reason),
        status::pending_text("/acme/widget", 15),
    ] {
        assert!(
            !text.is_empty() && !text.contains(['\n', '\r', '*', '`', '#']),
            "{text}"
        );
    }
    assert_eq!(status::reason(None), "the indexer gave no reason");
    assert_eq!(status::reason(Some("  ")), "the indexer gave no reason");
    assert_eq!(status::reason(Some("library moved to /a/b.")), "library moved to /a/b");
}
