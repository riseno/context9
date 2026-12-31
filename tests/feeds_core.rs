mod support;

use std::sync::{Arc, Mutex};

use app::catalogue::{counters, packages};
use app::feeds::{self, Feed, FeedRun, FeedState, Limits, Pulled, Release};
use app::ingest::refresh;
use app::models::{FeedCursor, Library, LibraryKind, LibraryPackage, LibraryState, LibraryVersion, VersionState};
use async_trait::async_trait;
use laravel::db;
use laravel::model::{create, update};
use laravel::process;
use laravel::testing::prelude::*;
use laravel::time::{Timestamp, ToSpan};
use support::counted;

type Seen = Arc<Mutex<Vec<(Option<String>, Option<String>)>>>;

/// Answers every pull the same way (`None` fails it) and records what it was asked from.
struct FakeFeed {
    name: &'static str,
    answer: Option<Pulled>,
    seen: Seen,
}

fn fake(name: &'static str, answer: Option<Pulled>) -> FakeFeed {
    FakeFeed {
        name,
        answer,
        seen: Seen::default(),
    }
}

#[async_trait]
impl Feed for FakeFeed {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn pull(&self, cursor: Option<&str>, etag: Option<&str>, _limits: &Limits) -> laravel::Result<Pulled> {
        let asked = (cursor.map(str::to_owned), etag.map(str::to_owned));
        self.seen.lock().unwrap().push(asked);
        self.answer.clone().ok_or_else(|| laravel::Error::msg("registry down"))
    }
}

fn pulled(releases: &[(&str, &str)]) -> Pulled {
    Pulled {
        releases: releases
            .iter()
            .map(|(name, version)| Release {
                registry: "npm",
                name: (*name).to_owned(),
                version: (*version).to_owned(),
            })
            .collect(),
        cursor: "7".to_owned(),
        etag: Some("e7".to_owned()),
        caught_up: true,
        states: vec![FeedState {
            feed: "crates:serde".to_owned(),
            cursor: Some("1.0.0".to_owned()),
            etag: None,
        }],
        gap: false,
    }
}

/// Runs stay queued, so that nothing is indexed.
fn feeds_on() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("CATALOGUE_FEEDS", "true")
        .create()
}

fn feeds_off() -> Application {
    app::testing::configure().create()
}

/// A website library, whose check starts a run without a remote to ask.
async fn library(slug: &str, kind: LibraryKind, package: &str) -> laravel::Result<(Library, LibraryVersion)> {
    let library = create!(Library::factory() {
        slug: slug,
        repo_url: format!("file:///nowhere{slug}"),
        kind: kind,
        state: LibraryState::Active,
    })
    .await?;
    let version = create!(LibraryVersion::factory() { library: &library }).await?;
    packages::record(library.id, "npm", package).await?;
    Ok((library, version))
}

async fn seen_versions() -> laravel::Result<Vec<Option<String>>> {
    Ok(LibraryPackage::query()
        .order_by(LibraryPackage::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|row| row.last_seen_version)
        .collect())
}

async fn checked_at() -> laravel::Result<Vec<Option<Timestamp>>> {
    Ok(LibraryVersion::query()
        .order_by(LibraryVersion::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|version| version.checked_at)
        .collect())
}

async fn row(feed: &str) -> laravel::Result<Option<FeedCursor>> {
    FeedCursor::first_where(FeedCursor::feed.eq(feed)).await
}

fn run(events: u64, matched: u64, checked: u64, started: u64) -> FeedRun {
    FeedRun {
        events,
        matched,
        checked,
        started,
    }
}

#[laravel::test(app = feeds_on)]
async fn cursor_advances_only_after_events_are_handled(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let (_, mut two) = library("/acme/two", LibraryKind::Website, "two").await?;
    update!(two { label: "refused" }).await?;
    db::query!("CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RAISE ''refused''; END'")
        .statement()
        .await?;
    db::query!(
        "CREATE TRIGGER refuse BEFORE UPDATE ON library_versions FOR EACH ROW
         WHEN (OLD.label = 'refused') EXECUTE FUNCTION refuse()"
    )
    .statement()
    .await?;
    let feed = fake("npm", Some(pulled(&[("one", "1.0.0"), ("two", "2.0.0")])));

    assert!(feeds::run_feed(&feed, false).await.is_err());

    let stored = row("npm").await?.expect("the failure is stored");
    assert_eq!((stored.cursor, stored.etag, stored.failures), (None, None, 1));
    assert!(row("crates:serde").await?.is_none(), "package state waits too");
    assert_eq!(seen_versions().await?, [Some("1.0.0".to_owned()), None]);
    assert_eq!(counted("feed_failure").await?, 1);

    db::query!("DROP TRIGGER refuse ON library_versions")
        .statement()
        .await?;
    assert_eq!(feeds::run_feed(&feed, false).await?.checked, 1, "only the second again");
    let stored = row("npm").await?.expect("stored");
    assert_eq!((stored.cursor.as_deref(), stored.failures), (Some("7"), 0));
    let state = row("crates:serde").await?.expect("stored");
    assert_eq!(state.cursor.as_deref(), Some("1.0.0"));
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn replayed_events_start_nothing(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let feed = fake("npm", Some(pulled(&[("one", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(1, 1, 1, 1));
    assert_eq!(feeds::run_feed(&feed, false).await?, run(1, 1, 0, 0));

    assert_eq!(counted("refresh_run").await?, 1);
    assert_eq!((counted("feed_event").await?, counted("feed_pull").await?), (1, 2));
    let asked = feed.seen.lock().unwrap().clone();
    assert_eq!(asked, [(None, None), (Some("7".to_owned()), Some("e7".to_owned()))]);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_failed_check_leaves_the_release_unseen(_app: Application) -> laravel::Result<()> {
    library("/acme/gone", LibraryKind::Git, "gone").await?;
    let feed = fake("npm", Some(pulled(&[("gone", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(1, 1, 1, 0));

    assert_eq!(seen_versions().await?, [None]);
    // The cursor moves on, so only `refresh::run_due` is left to retry it.
    assert_eq!(checked_at().await?, [None]);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_gap_makes_the_registrys_default_versions_due(_app: Application) -> laravel::Result<()> {
    let (one, _) = library("/acme/one", LibraryKind::Website, "one").await?;
    create!(LibraryVersion::factory() { library: &one, label: "v1", is_default: false }).await?;
    let (other, _) = library("/acme/other", LibraryKind::Website, "other").await?;
    db::query!("UPDATE library_packages SET registry = 'pypi' WHERE library_id = {other.id}")
        .update()
        .await?;
    db::query!("UPDATE library_versions SET checked_at = now()")
        .update()
        .await?;
    let feed = fake(
        "npm",
        Some(Pulled {
            gap: true,
            ..pulled(&[])
        }),
    );
    let due = async || -> laravel::Result<Vec<bool>> { Ok(checked_at().await?.iter().map(Option::is_none).collect()) };

    feeds::run_feed(&feed, true).await?;
    assert_eq!(due().await?, [false, false, false]);

    feeds::run_feed(&feed, false).await?;
    assert_eq!(due().await?, [true, false, false]);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_name_no_column_holds_does_not_block_the_feed(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let feed = fake("npm", Some(pulled(&[("bad\0name", "1.0.0"), ("one", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(2, 1, 1, 1));
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn unknown_package_is_ignored(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let feed = fake("npm", Some(pulled(&[("other", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(1, 0, 0, 0));

    assert_eq!(counted("feed_event").await?, 0);
    assert_eq!(row("npm").await?.and_then(|row| row.cursor).as_deref(), Some("7"));
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn package_in_two_libraries_checks_each_once(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "shared").await?;
    let (two, _) = library("/acme/two", LibraryKind::Website, "shared").await?;
    create!(LibraryVersion::factory() { library: &two, label: "v1", is_default: false }).await?;
    let feed = fake("npm", Some(pulled(&[("shared", "1.0.0"), ("shared", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(2, 2, 2, 2));

    assert_eq!(
        seen_versions().await?,
        [Some("1.0.0".to_owned()), Some("1.0.0".to_owned())]
    );
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_pull_checks_each_library_once(_app: Application) -> laravel::Result<()> {
    let (one, _) = library("/acme/one", LibraryKind::Website, "one").await?;
    packages::record(one.id, "npm", "two").await?;
    let releases = [("one", "1.0.0"), ("one", "2.0.0"), ("two", "1.0.0")];
    let feed = fake("npm", Some(pulled(&releases)));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(3, 3, 1, 1));

    assert_eq!(
        seen_versions().await?,
        [Some("2.0.0".to_owned()), Some("1.0.0".to_owned())]
    );
    assert_eq!(counted("feed_event").await?, 3);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_failed_check_is_not_repeated_and_leaves_every_release_unseen(_app: Application) -> laravel::Result<()> {
    let (gone, _) = library("/acme/gone", LibraryKind::Git, "gone").await?;
    packages::record(gone.id, "npm", "gone-too").await?;
    let feed = fake("npm", Some(pulled(&[("gone", "1.0.0"), ("gone-too", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(2, 2, 1, 0));

    assert_eq!(seen_versions().await?, [None, None]);
    assert_eq!(checked_at().await?, [None]);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn one_feed_failing_does_not_stop_the_others_and_backs_off(app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let down = fake("pypi", None);
    let asked = down.seen.clone();
    let feeds: [Box<dyn Feed>; 2] = [Box::new(down), Box::new(fake("npm", Some(pulled(&[("one", "1.0.0")]))))];
    let outcomes = async || -> laravel::Result<Vec<(String, bool)>> {
        let results = feeds::run_each(&feeds, false).await?;
        Ok(results
            .into_iter()
            .map(|(name, result)| (name, result.is_ok()))
            .collect())
    };
    let (pypi, npm) = (("pypi".to_owned(), false), ("npm".to_owned(), true));
    app.freeze_second();

    assert_eq!(outcomes().await?, [pypi.clone(), npm.clone()]);
    assert_eq!(row("pypi").await?.expect("stored").failures, 1);

    // One failure waits twice the 120 seconds of a pull.
    app.travel(239.seconds());
    assert_eq!(outcomes().await?, std::slice::from_ref(&npm));
    app.travel(1.seconds());
    assert_eq!(outcomes().await?, [pypi.clone(), npm.clone()]);
    assert_eq!(row("pypi").await?.expect("stored").failures, 2);
    app.travel(479.seconds());
    assert_eq!(outcomes().await?, [npm]);
    assert_eq!(asked.lock().unwrap().len(), 2);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn dry_run_changes_nothing(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let feed = fake("npm", Some(pulled(&[("one", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, true).await?, run(1, 1, 0, 0));
    assert!(feeds::run_feed(&fake("pypi", None), true).await.is_err());

    assert!(FeedCursor::query().get().await?.is_empty());
    assert_eq!(seen_versions().await?, [None]);
    assert!(counters::day(laravel::time::today()).await?.is_empty());
    Ok(())
}

#[laravel::test(app = feeds_off)]
async fn feeds_off_runs_nothing(_app: Application) -> laravel::Result<()> {
    let feed = fake("npm", Some(pulled(&[])));
    let asked = feed.seen.clone();
    let feeds: [Box<dyn Feed>; 1] = [Box::new(feed)];

    assert!(feeds::run_each(&feeds, false).await?.is_empty());
    assert!(asked.lock().unwrap().is_empty());

    // The owner reads what the feeds would match before turning them on.
    assert_eq!(feeds::run_each(&feeds, true).await?.len(), 1);
    Ok(())
}

fn scanning() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("CATALOGUE_FEEDS", "true")
        .with_env("GITHUB_TOKEN", "t")
        .create()
}

#[laravel::test(app = scanning)]
async fn a_release_the_head_scan_watches_is_left_to_it(app: Application) -> laravel::Result<()> {
    app.freeze_second();
    let (mut one, mut version) = library("/acme/one", LibraryKind::Git, "one").await?;
    update!(one {
        repo_url: "https://github.com/acme/one"
    })
    .await?;
    update!(version {
        git_ref: None::<String>,
        commit_sha: Some("1111111111111111111111111111111111111111".to_owned()),
        state: VersionState::Finalized,
        generation: 1,
        scanned_at: Some(laravel::now().timestamp()),
        read_at: Some(laravel::now().timestamp()),
        checked_at: Some(laravel::now().minus(168.hours()).timestamp())
    })
    .await?;
    let _git = process::fake().prevent_stray_processes();
    let feed = fake("npm", Some(pulled(&[("one", "1.0.0")])));

    assert_eq!(feeds::run_feed(&feed, false).await?, run(1, 1, 0, 0));

    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.scanned_at, None);
    assert_eq!(seen_versions().await?, [Some("1.0.0".to_owned())]);
    assert_eq!((counted("feed_event").await?, counted("refresh_run").await?), (1, 0));
    // The scan has a little while to read it, and the healthy feed does not stand in for the scan.
    assert_eq!(refresh::run_due().await?.checked, 0);
    app.travel(2.hours());
    assert_eq!(refresh::run_due().await?.checked, 1);
    Ok(())
}

#[laravel::test(app = feeds_on)]
async fn a_release_during_a_live_run_is_checked_again(_app: Application) -> laravel::Result<()> {
    library("/acme/one", LibraryKind::Website, "one").await?;
    let first = fake("npm", Some(pulled(&[("one", "1.0.0")])));
    assert_eq!(feeds::run_feed(&first, false).await?, run(1, 1, 1, 1));
    let second = fake("npm", Some(pulled(&[("one", "2.0.0")])));

    assert_eq!(feeds::run_feed(&second, false).await?, run(1, 1, 1, 0));

    assert_eq!(seen_versions().await?, [Some("1.0.0".to_owned())]);
    assert_eq!(checked_at().await?, [None]);
    // The tick that finds the run still live leaves it due.
    refresh::run_due().await?;
    assert_eq!(checked_at().await?, [None]);
    Ok(())
}
