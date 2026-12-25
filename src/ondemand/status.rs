//! Where a library stands on its way to being served, and what an agent is told meanwhile.

use std::sync::LazyLock;

use laravel::db;
use laravel::time::Timestamp;
use regex::Regex;

use crate::config::ondemand::OnDemand;
use crate::models::{Library, LibraryState, LibraryVersion, VersionState};

/// The shortest "ask again" wait, so an agent never polls in a tight loop.
const MIN_ETA_SECONDS: u64 = 15;
const MAX_REASON_CHARS: usize = 200;

/// A failed command as `ProcessFailed` words it: its arguments name the server's paths.
static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"the command `([^\s`]+)[^`]*`").expect("a pattern"));
/// An absolute path of three parts or more, as the server's are; a library ID has two.
// ponytail: a path holding a space is cut at the space; match the work dir itself if one ever does.
static PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(^|[\s'"`=(])/(?:[^\s/'"`]+/){2,}[^\s'"`]*"#).expect("a pattern"));
/// A URL's user and password.
static USERINFO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"://[^/\s@]+@").expect("a pattern"));

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// The default version is served.
    Ready,
    /// Queued or indexing, nothing served yet.
    Pending { eta_seconds: u64 },
    /// The first run failed, and the next lookup after the retry delay starts another; or neither
    /// it nor any on-demand run has moved for three times `ONDEMAND_STALE_MINUTES`, and the requeue
    /// starts it once it is lost.
    Failed { reason: String, retry_in_seconds: u64 },
    /// The first run failed and the retry delay has passed.
    RetryDue,
    /// Disallowed: by its owner, an operator (a takedown among them), the licence check or a cap.
    Rejected { reason: String },
}

/// The status of the library with this ID, `None` when there is none.
pub async fn status_of(slug: &str) -> laravel::Result<Option<Status>> {
    let Some(library) = Library::first_where(Library::slug.eq(slug)).await? else {
        return Ok(None);
    };
    let version = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
        .first()
        .await?;
    let error = version.as_ref().and_then(|version| version.error.clone());
    if library.state == LibraryState::Disallowed {
        return Ok(Some(Status::Rejected {
            reason: reason(error.as_deref()),
        }));
    }
    let Some(version) = version else {
        return Ok(Some(pending(laravel::now().timestamp())));
    };
    if version.generation > 0 {
        return Ok(Some(Status::Ready));
    }
    let config = OnDemand::current();
    if version.state == VersionState::Error {
        let retry_in = (config.retry_minutes * 60).saturating_sub(seconds_since(version.updated_at));
        return Ok(Some(match retry_in {
            0 => Status::RetryDue,
            seconds => Status::Failed {
                reason: reason(error.as_deref()),
                retry_in_seconds: seconds,
            },
        }));
    }
    // Nothing has moved for three requeue windows: telling the agent to ask again in 15 seconds
    // would keep it polling a queue nobody works.
    let stale_seconds = config.stale_minutes.saturating_mul(60);
    if seconds_since(last_moved(&version).await?) > stale_seconds.saturating_mul(3) {
        return Ok(Some(Status::Failed {
            reason: "the indexer is not running".to_owned(),
            retry_in_seconds: stale_seconds,
        }));
    }
    Ok(Some(pending(version.created_at)))
}

/// The latest of the version's last change and the last move of any on-demand run (its start,
/// each batch its embedding saves, its end): a long run moves itself, and a version waiting on the
/// `ondemand` queue moves with the runs ahead of it, so either is pending while the worker works.
// ponytail: reads every on-demand run's `updated_at`; ceiling: index_runs in the hundreds of
// thousands, then index `updated_at` or prune finished runs.
async fn last_moved(version: &LibraryVersion) -> laravel::Result<Timestamp> {
    let run: Option<Timestamp> = db::query!(
        "SELECT max(r.updated_at) FROM index_runs r
         JOIN library_versions v ON v.id = r.library_version_id
         JOIN libraries l ON l.id = v.library_id
         WHERE l.origin = 'on_demand'"
    )
    .scalar::<Option<Timestamp>>()
    .await?
    .flatten();
    Ok(run.map_or(version.updated_at, |run| run.max(version.updated_at)))
}

fn pending(since: Timestamp) -> Status {
    let eta = OnDemand::current().eta_seconds.saturating_sub(seconds_since(since));
    Status::Pending {
        eta_seconds: eta.max(MIN_ETA_SECONDS),
    }
}

fn seconds_since(at: Timestamp) -> u64 {
    u64::try_from(laravel::now().timestamp().duration_since(at).as_secs()).unwrap_or(0)
}

/// A run's error as one line of at most 200 characters, without a final period, a command's
/// arguments, an absolute path or a URL's credentials: agents and the website both show it.
pub fn reason(error: Option<&str>) -> String {
    let line = error
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let line = COMMAND.replace_all(&line, "the command `${1}`");
    let line = PATH.replace_all(&line, "${1}…");
    let line = USERINFO.replace_all(&line, "://");
    let line: String = line.chars().take(MAX_REASON_CHARS).collect();
    match line.trim_end_matches('.') {
        "" => "the indexer gave no reason".to_owned(),
        line => line.to_owned(),
    }
}

pub fn pending_text(slug: &str, eta_seconds: u64) -> String {
    format!(
        "{slug} is being indexed. This is not an error. Ask again in about {eta_seconds} seconds with the same \
         library ID; until then there is no documentation to return."
    )
}

pub fn failed_text(slug: &str, reason: &str, retry_in_seconds: u64) -> String {
    format!(
        "Indexing {slug} failed: {reason}. It will be tried again in about {}. This is not an error in your \
         request.",
        minutes(retry_in_seconds)
    )
}

pub fn rejected_text(slug: &str, reason: &str) -> String {
    format!("{slug} cannot be indexed: {reason}.")
}

/// For a lookup the quota or the pending cap stopped: when to try again. Text rather than a tool
/// error, which would make an agent give up.
pub fn limited_text(retry_after_seconds: u64) -> String {
    format!(
        "New libraries are being added at a limited rate. Try this lookup again in about {}.",
        minutes(retry_after_seconds)
    )
}

/// `1 minute`, or `{n} minutes`, rounded up.
pub fn minutes(seconds: u64) -> String {
    match seconds.div_ceil(60).max(1) {
        1 => "1 minute".to_owned(),
        minutes => format!("{minutes} minutes"),
    }
}
