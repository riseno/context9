//! Release feeds: each registry's list of what was published, read from where the last pull
//! stopped, so that only the libraries that released are checked.

pub mod conditional;
pub mod golang;
pub mod heads;
pub mod npm;
pub mod packagist;
pub mod pypi;
pub mod rubygems;

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use laravel::db;
use laravel::http::client::{PendingRequest, StreamedResponse, reqwest};
use laravel::model::update;
use laravel::task;

use crate::catalogue::counters::{self, Counter};
use crate::catalogue::packages;
use crate::config::catalogue::Catalogue;
use crate::config::ondemand::OnDemand;
use crate::ingest::net;
use crate::ingest::refresh::{self, Checked, RunSummary};
use crate::models::{FeedCursor, Library, LibraryKind, LibraryPackage, LibraryVersion};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// As `library_packages.registry` names it.
    pub registry: &'static str,
    pub name: String,
    /// What tells this release from the package's last one: its version, or `@{marker}` for a
    /// feed that names none.
    pub version: String,
}

/// One package's own place in a feed that has no change stream, kept as its own `feed_cursors` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedState {
    pub feed: String,
    pub cursor: Option<String>,
    pub etag: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Pulled {
    pub releases: Vec<Release>,
    /// Past the last release returned, and no further: a pull cut short by a limit must not skip any.
    pub cursor: String,
    /// Replaces the stored one, `None` included.
    pub etag: Option<String>,
    /// Nothing was left to read.
    pub caught_up: bool,
    /// Written once the releases are handled.
    pub states: Vec<FeedState>,
    /// Releases were lost, so which libraries released is unknown.
    pub gap: bool,
}

/// A pull of a feed whose whole place is one number.
fn pulled(releases: Vec<Release>, position: u64, caught_up: bool) -> Pulled {
    Pulled {
        releases,
        cursor: position.to_string(),
        etag: None,
        caught_up,
        states: Vec::new(),
        gap: false,
    }
}

/// Where one pull stops.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_events: usize,
    pub max_bytes: u64,
    pub max_seconds: u64,
}

#[async_trait]
pub trait Feed: Send + Sync {
    /// Also the feed's `feed_cursors` key.
    fn name(&self) -> &'static str;

    /// Reads what was published after `cursor` (`None` on the first pull). It writes nothing:
    /// [`run_feed`] stores what is returned. Read bodies with `net::body_within`.
    async fn pull(&self, cursor: Option<&str>, etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled>;
}

/// Sends a feed's request and hands the answer to `read`, both within `max_seconds`. No redirect is
/// followed, and a status of 300 or more, those in `also` apart, is an error.
pub(crate) async fn fetch<T>(
    source: &str,
    request: PendingRequest,
    also: &[u16],
    limits: &Limits,
    read: impl AsyncFnOnce(StreamedResponse) -> laravel::Result<T>,
) -> laravel::Result<T> {
    let answer = async {
        let response = request
            .user_agent(net::USER_AGENT)
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()))
            .stream()
            .await?;
        let status = response.status().as_u16();
        if status >= 300 && !also.contains(&status) {
            let message = format!("{source} answered status {status}");
            return Err(match status {
                408 | 429 | 500.. => laravel::Error::msg(message),
                _ => net::refused(message),
            });
        }
        read(response).await
    };
    task::timeout(Duration::from_secs(limits.max_seconds), answer)
        .await
        .map_err(|_| laravel::Error::msg(format!("{source} did not answer in time")))?
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeedRun {
    /// Releases pulled.
    pub events: u64,
    /// Releases of a package some library ships.
    pub matched: u64,
    /// Versions checked, and those a run started for.
    pub checked: u64,
    pub started: u64,
}

/// The feeds of the registries, one line each.
fn registered() -> Vec<Box<dyn Feed>> {
    vec![
        Box::new(conditional::Conditional::CRATES),
        Box::new(conditional::Conditional::MAVEN),
        Box::new(golang::Golang),
        Box::new(npm::Npm),
        Box::new(packagist::Packagist),
        Box::new(pypi::Pypi),
        Box::new(rubygems::Rubygems),
    ]
}

/// The feed of the registry `name`.
pub fn named(name: &str) -> Option<Box<dyn Feed>> {
    registered().into_iter().find(|feed| feed.name() == name)
}

/// Pulls `feed` from its stored place, checks once the default version of each library that released,
/// and only then stores the new place, so a pull that fails is read again. A failure keeps the
/// place and is counted for [`run_each`]'s backoff. A dry run pulls and matches, and writes nothing.
pub async fn run_feed(feed: &dyn Feed, dry_run: bool) -> laravel::Result<FeedRun> {
    let run = pull_and_check(feed, dry_run).await;
    if run.is_err() && !dry_run {
        counters::count(Counter::FeedFailure, 1).await;
        if let Err(error) = store_failure(feed.name()).await {
            laravel::report(error);
        }
    }
    run
}

async fn pull_and_check(feed: &dyn Feed, dry_run: bool) -> laravel::Result<FeedRun> {
    let config = Catalogue::current();
    let limits = Limits {
        max_events: usize::try_from(config.feed_max_events).unwrap_or(usize::MAX),
        max_bytes: config.feed_max_bytes,
        max_seconds: config.feed_max_seconds,
    };
    let stored = stored_cursor(feed.name()).await?;
    let (cursor, etag) = stored.map(|row| (row.cursor, row.etag)).unwrap_or_default();
    if !dry_run {
        counters::count(Counter::FeedPull, 1).await;
    }
    let pulled = feed.pull(cursor.as_deref(), etag.as_deref(), &limits).await?;

    // Before the checks, so that what they check is not due again.
    if pulled.gap && !dry_run {
        recheck(feed.name()).await?;
    }
    let mut matched = 0;
    let mut summary = RunSummary::default();
    // Every release was pulled before the first check, so one check covers all of a library's.
    let mut checks = HashMap::new();
    for release in &pulled.releases {
        let libraries = packages::libraries_for(release.registry, &release.name).await?;
        matched += u64::from(!libraries.is_empty());
        if !dry_run {
            for library in libraries {
                check(release, &library, &mut checks, &mut summary).await?;
            }
        }
    }

    if !dry_run {
        for state in &pulled.states {
            store_cursor(&state.feed, state.cursor.as_deref(), state.etag.as_deref()).await?;
        }
        store_cursor(feed.name(), Some(&pulled.cursor), pulled.etag.as_deref()).await?;
    }
    Ok(FeedRun {
        events: pulled.releases.len() as u64,
        matched,
        checked: summary.checked,
        started: summary.started,
    })
}

/// Makes the default version of each library shipping one of `registry`'s packages due, so that
/// `refresh::run_due` takes them first, a batch at a time.
async fn recheck(registry: &str) -> laravel::Result<()> {
    db::query!(
        "UPDATE library_versions SET checked_at = NULL
         WHERE is_default AND library_id IN (SELECT library_id FROM library_packages WHERE registry = {registry})"
    )
    .update()
    .await?;
    Ok(())
}

/// Checks the library's default version unless the release was seen, or takes this pull's answer
/// from `checks`. A version the head scan watches is not checked but made due for the next scan,
/// which starts a run only if the documentation moved. A check that failed, or that found a run
/// already live, leaves the release unseen and the version due: the feed moves past the release, so
/// `refresh::run_due` retries it.
async fn check(
    release: &Release,
    library: &Library,
    checks: &mut HashMap<u64, Checked>,
    summary: &mut RunSummary,
) -> laravel::Result<()> {
    let name = packages::stored(release.registry, &release.name).into_owned();
    let Some(mut package) = LibraryPackage::first_where(
        LibraryPackage::library_id.eq(library.id)
            & LibraryPackage::registry.eq(release.registry)
            & LibraryPackage::name.eq(name),
    )
    .await?
    else {
        return Ok(());
    };
    if package.last_seen_version.as_deref() == Some(release.version.as_str()) {
        return Ok(());
    }
    let checked = match checks.get(&library.id) {
        Some(&checked) => checked,
        None => {
            let Some(version) = LibraryVersion::query()
                .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
                .first()
                .await?
            else {
                return Ok(());
            };
            let checked = if scan_watches(library, &version) {
                db::query!("UPDATE library_versions SET scanned_at = NULL WHERE id = {version.id}")
                    .update()
                    .await?;
                Checked::Unchanged
            } else {
                let checked = refresh::check(&version, library, false).await?;
                summary.add(checked);
                if !handled(checked) {
                    db::query!("UPDATE library_versions SET checked_at = NULL WHERE id = {version.id}")
                        .update()
                        .await?;
                }
                checked
            };
            checks.insert(library.id, checked);
            checked
        }
    };
    counters::count(Counter::FeedEvent, 1).await;
    if handled(checked) {
        update!(package {
            last_seen_version: Some(release.version.clone())
        })
        .await?;
    }
    Ok(())
}

fn handled(checked: Checked) -> bool {
    matches!(checked, Checked::Started | Checked::Unchanged)
}

fn scan_watches(library: &Library, version: &LibraryVersion) -> bool {
    !OnDemand::current().github_token.is_empty()
        && library.kind == LibraryKind::Git
        && heads::covers(
            &library.repo_url,
            version.git_ref.as_deref(),
            version.commit_sha.as_deref(),
        )
}

async fn stored_cursor(feed: &str) -> laravel::Result<Option<FeedCursor>> {
    FeedCursor::first_where(FeedCursor::feed.eq(feed)).await
}

pub(crate) async fn store_cursor(feed: &str, cursor: Option<&str>, etag: Option<&str>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    db::query!(
        "INSERT INTO feed_cursors (feed, cursor, etag, failures, updated_at)
         VALUES ({feed}, {cursor}, {etag}, 0, {now})
         ON CONFLICT (feed) DO UPDATE SET cursor = excluded.cursor, etag = excluded.etag,
             failures = 0, updated_at = excluded.updated_at"
    )
    .insert()
    .await?;
    Ok(())
}

async fn store_failure(feed: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    db::query!(
        "INSERT INTO feed_cursors (feed, failures, updated_at) VALUES ({feed}, 1, {now})
         ON CONFLICT (feed) DO UPDATE SET failures = feed_cursors.failures + 1,
             updated_at = excluded.updated_at"
    )
    .insert()
    .await?;
    Ok(())
}

/// [`run_each`] over the registries' feeds.
pub async fn run_all(dry_run: bool) -> laravel::Result<Vec<(String, laravel::Result<FeedRun>)>> {
    run_each(&registered(), dry_run).await
}

/// [`run_feed`] for each of `feeds`, one failing never stopping the next. A feed that failed waits
/// `CATALOGUE_FEED_MAX_SECONDS` doubled for each failure in a row, at most 32 times, and has no
/// outcome meanwhile. With `CATALOGUE_FEEDS` off only a dry run runs: it shows what turning the
/// feeds on would match.
pub async fn run_each(
    feeds: &[Box<dyn Feed>],
    dry_run: bool,
) -> laravel::Result<Vec<(String, laravel::Result<FeedRun>)>> {
    let config = Catalogue::current();
    let mut outcomes = Vec::new();
    if !config.feeds && !dry_run {
        return Ok(outcomes);
    }
    for feed in feeds {
        if let Some(row) = stored_cursor(feed.name()).await?
            && row.failures > 0
        {
            let wait = config.feed_max_seconds.saturating_mul(1 << row.failures.min(5));
            if !refresh::is_due(
                Some(row.updated_at),
                laravel::now().timestamp(),
                Duration::from_secs(wait),
            ) {
                continue;
            }
        }
        outcomes.push((feed.name().to_owned(), run_feed(feed.as_ref(), dry_run).await));
    }
    Ok(outcomes)
}
