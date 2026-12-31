//! Keeping indexed versions current: popular libraries are checked more often, a git version
//! only re-indexes when its ref names a new commit, and a source that cannot be reached is
//! checked less and less often. A refresh never deletes served documents.

use std::str::FromStr;
use std::time::{Duration, Instant};

use context9_parser::clean;
use laravel::db;
use laravel::model::update;
use laravel::time::{Dates, SignedDuration, Timestamp, ToSpan};
use laravel::workflow::Started;
use serde::Serialize;

use crate::catalogue::counters::{self, Counter};
use crate::config::catalogue::Catalogue;
use crate::config::ondemand::OnDemand;
use crate::config::refresh::Refresh;
use crate::feeds::heads;
use crate::ingest::git;
use crate::models::{Library, LibraryKind, LibraryVersion};
use crate::workflows::IndexLibraryVersion;

/// How recently a watcher must have worked for `run_due` to rely on it.
const EVIDENCE_HOURS: i64 = 48;
/// How long the hourly head scan has to read a release before its last read stops counting.
const RELEASE_HOURS: i64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Hot,
    Warm,
    Cold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    Unchanged,
    Started,
    /// A run was already live, so it may have missed what this check was for.
    Running,
    Failed,
}

/// A version's ref could not be read; reported, and the version is checked less often.
#[derive(Debug, thiserror::Error)]
#[error("could not check {slug} {label}: {reason}")]
pub struct CheckFailed {
    pub slug: String,
    pub label: String,
    /// The error on one line, cut to 300 characters.
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RunSummary {
    pub checked: u64,
    pub started: u64,
    pub failed: u64,
}

impl RunSummary {
    pub fn add(&mut self, checked: Checked) {
        self.checked += 1;
        match checked {
            Checked::Started => self.started += 1,
            Checked::Failed => self.failed += 1,
            Checked::Running | Checked::Unchanged => {}
        }
    }
}

pub fn tier(queries_30d: i64, config: &Refresh) -> Tier {
    match queries_30d {
        queries if queries >= config.hot_queries => Tier::Hot,
        queries if queries >= config.warm_queries => Tier::Warm,
        _ => Tier::Cold,
    }
}

/// Cold for versions other than the default and for sources other than git; doubled for each
/// check that failed in a row, at most 32 times.
pub fn interval(tier: Tier, is_default: bool, kind: LibraryKind, failures: i32, config: &Refresh) -> Duration {
    let hours = match tier {
        _ if !is_default || kind != LibraryKind::Git => config.cold_hours,
        Tier::Hot => config.hot_hours,
        Tier::Warm => config.warm_hours,
        Tier::Cold => config.cold_hours,
    };
    let backoff = 1 << failures.clamp(0, 5);
    Duration::from_secs(hours * 3600 * backoff)
}

/// A version never checked is due.
pub fn is_due(checked_at: Option<Timestamp>, now: Timestamp, interval: Duration) -> bool {
    let interval = SignedDuration::try_from(interval).unwrap_or(SignedDuration::MAX);
    checked_at.is_none_or(|at| now.duration_since(at) >= interval)
}

/// Whether the documentation may differ from what the version serves, given its repository's head
/// and the head's [`git::docs_digest`] (or docs folder tree). An id unknown on either side counts
/// as moved, unless the head is the indexed commit.
pub fn docs_moved(version: &LibraryVersion, head_sha: &str, docs_oid: Option<&str>) -> bool {
    version.commit_sha.as_deref() != Some(head_sha)
        && (version.docs_oid.is_none() || version.docs_oid.as_deref() != docs_oid)
}

/// Queues the version first for the head scan, and lets its last read count only a little longer:
/// its release is not seen again, so a scan that cannot read it must not count as watching it.
pub(crate) async fn await_scan(version_id: u64) -> laravel::Result<()> {
    let expiring = laravel::now()
        .minus((EVIDENCE_HOURS - RELEASE_HOURS).hours())
        .timestamp();
    // `LEAST` skips a NULL, which would count a version never read as read.
    db::query!(
        "UPDATE library_versions
         SET scanned_at = NULL, read_at = CASE WHEN read_at IS NOT NULL THEN LEAST(read_at, {expiring}) END
         WHERE id = {version_id}"
    )
    .update()
    .await?;
    Ok(())
}

/// Starts a run when the source may have changed: for git, when the version's ref names a commit
/// other than the served one (`ls-remote`); for other sources, always (the run ends early when
/// the content digest is the same). `force` always starts a forced run. Records the check, and
/// counts failures in a row for the backoff: failed checks here, failed runs in `pipeline::fail`.
pub async fn check(version: &LibraryVersion, library: &Library, force: bool) -> laravel::Result<Checked> {
    let checked = match library.kind {
        LibraryKind::Git if !force => {
            counters::count(Counter::RemoteCheck, 1).await;
            match git::resolve_ref(&library.repo_url, version.git_ref.as_deref()).await {
                Err(error) => {
                    laravel::report(CheckFailed {
                        slug: library.slug.clone(),
                        label: version.label.clone(),
                        reason: clean(&error.to_string(), 300)
                            .unwrap_or_default()
                            .replace(char::is_control, ""),
                    });
                    Checked::Failed
                }
                Ok((sha, _)) if version.commit_sha.as_deref() == Some(sha.as_str()) => Checked::Unchanged,
                Ok(_) => run(version.id, library, false).await?,
            }
        }
        _ => run(version.id, library, force).await?,
    };
    let mut version = LibraryVersion::find_or_fail(version.id).await?;
    // A version made due stays so until a check finds no run live.
    if checked == Checked::Running && version.checked_at.is_none() {
        return Ok(checked);
    }
    let failures = match checked {
        Checked::Failed => version.check_failures.saturating_add(1),
        Checked::Started | Checked::Running => version.check_failures,
        Checked::Unchanged => 0,
    };
    update!(version {
        checked_at: laravel::now(),
        check_failures: failures
    })
    .await?;
    Ok(checked)
}

async fn run(version_id: u64, library: &Library, force: bool) -> laravel::Result<Checked> {
    Ok(match start(version_id, library, force).await? {
        true => Checked::Started,
        false => Checked::Running,
    })
}

/// `check` for each of `versions`, in order.
pub async fn check_versions(
    library: &Library,
    versions: &[LibraryVersion],
    force: bool,
) -> laravel::Result<RunSummary> {
    let mut summary = RunSummary::default();
    for version in versions {
        summary.add(check(version, library, force).await?);
    }
    Ok(summary)
}

/// Whether a run was started; `false` when one is already live.
pub(crate) async fn start(version_id: u64, library: &Library, force: bool) -> laravel::Result<bool> {
    let run = match force {
        true => IndexLibraryVersion::forced(version_id),
        false => IndexLibraryVersion::new(version_id),
    };
    let started = !matches!(run.start_once(library.origin).await?, Started::Existing(_));
    if started {
        counters::count(Counter::RefreshRun, 1).await;
    }
    Ok(started)
}

/// Checks the due versions of active libraries no takedown covers (finalized, or in error),
/// oldest check first, at most `REFRESH_BATCH`, starting none after `REFRESH_MAX_SECONDS`. A
/// version whose first run failed serves nothing yet, so it is retried on the hot schedule, with
/// the same backoff. A row that fails is reported and skipped.
///
/// With `CATALOGUE_FEEDS` on, a default git version that the head scan or a registry's feed watches
/// is checked every `CATALOGUE_SAFETY_NET_DAYS` instead, as long as the watcher worked in the last
/// [`EVIDENCE_HOURS`]: a scan that read it, or a pull of its feed that did not fail. A feed leaves a
/// release of a version the scan watches to the scan, so only the scan's read counts for one. While its
/// checks or runs fail it keeps its tier, as a feed does not report a release twice.
// ponytail: every version not checked within the shortest interval is read and `is_due` picks in
// Rust, so a cold library checked long ago never crowds out a due hot one; compute the due time in
// SQL if that read grows slow. Checks run one at a time, one `ls-remote` each; add a small
// concurrency limit if the due versions outnumber what one tick can check.
pub async fn run_due() -> laravel::Result<RunSummary> {
    let config = Refresh::current();
    let catalogue = Catalogue::current();
    let safety_net = Duration::from_secs(catalogue.safety_net_days.saturating_mul(24 * 3600));
    let scanning = !OnDemand::current().github_token.is_empty();
    let started = Instant::now();
    let now = laravel::now();
    let since = now.minus(30.days()).date();
    let due_before: Timestamp = now
        .minus(i64::try_from(config.hot_hours).unwrap_or(i64::MAX).hours())
        .timestamp();
    let evidence: Timestamp = now.minus(EVIDENCE_HOURS.hours()).timestamp();
    let rows = db::query!(
        "SELECT v.id, v.is_default, v.generation, v.check_failures, v.checked_at, v.git_ref,
                v.commit_sha, l.kind, l.repo_url,
                COALESCE(v.read_at > {evidence}, FALSE) AS read,
                EXISTS (SELECT 1 FROM library_packages p JOIN feed_cursors c ON c.feed = p.registry
                        WHERE p.library_id = l.id AND c.failures = 0 AND c.updated_at > {evidence}) AS fed,
                COALESCE(q.queries, 0)::bigint AS queries
         FROM library_versions v JOIN libraries l ON l.id = v.library_id
         LEFT JOIN (SELECT library_id, SUM(queries) AS queries FROM query_stats
                    WHERE day > {since} GROUP BY library_id) q ON q.library_id = l.id
         WHERE l.state = 'active' AND v.state IN ('finalized', 'error')
           AND (v.checked_at IS NULL OR v.checked_at <= {due_before})
           AND NOT EXISTS (SELECT 1 FROM takedowns t
                           WHERE t.slug = lower(l.slug) OR t.repo_url = lower(l.repo_url))
         ORDER BY v.checked_at NULLS FIRST, v.id"
    )
    .select()
    .await?;

    let mut summary = RunSummary::default();
    for row in &rows {
        if summary.checked >= config.batch as u64
            || (summary.checked > 0 && started.elapsed() >= Duration::from_secs(config.max_seconds))
        {
            break;
        }
        let checked: laravel::Result<Option<Checked>> = async {
            let kind = LibraryKind::from_str(&row.try_get::<String>("kind")?).map_err(laravel::Error::msg)?;
            let failures = row.try_get("check_failures")?;
            let is_default: bool = row.try_get("is_default")?;
            let covered = || -> laravel::Result<bool> {
                if !catalogue.feeds || !is_default || kind != LibraryKind::Git || failures > 0 {
                    return Ok(false);
                }
                let scan_watches = scanning
                    && heads::covers(
                        &row.try_get::<String>("repo_url")?,
                        row.try_get::<Option<String>>("git_ref")?.as_deref(),
                        row.try_get::<Option<String>>("commit_sha")?.as_deref(),
                    );
                row.try_get(if scan_watches { "read" } else { "fed" })
            };
            let interval = match row.try_get::<i32>("generation")? {
                0 => interval(Tier::Hot, true, kind, failures, &config),
                _ if covered()? => safety_net,
                _ => interval(
                    tier(row.try_get("queries")?, &config),
                    is_default,
                    kind,
                    failures,
                    &config,
                ),
            };
            if !is_due(row.try_get("checked_at")?, now.timestamp(), interval) {
                return Ok(None);
            }
            // A default run checked earlier in this tick may have deleted the version.
            let Some(version) = LibraryVersion::find(row.try_get::<u64>("id")?).await? else {
                return Ok(None);
            };
            let library = Library::find_or_fail(version.library_id).await?;
            check(&version, &library, false).await.map(Some)
        }
        .await;
        match checked {
            Ok(Some(checked)) => summary.add(checked),
            Ok(None) => {}
            Err(error) => {
                summary.add(Checked::Failed);
                laravel::report(error);
            }
        }
    }
    Ok(summary)
}
