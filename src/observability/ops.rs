//! The server's work as the operator sees it: the status page, `/metrics` and `alerts:check`.
//! What only one process knows (GitHub's last rate headers, the daily trust recompute, the shed)
//! is kept in the cache, which every process shares.

use laravel::cache;
use laravel::db;
use laravel::time::{Dates, Timestamp, ToSpan};
use serde::Serialize;

use crate::ai;
use crate::config::limits::Limits;
use crate::models::{Library, Submission, SubmissionState};
use crate::observability::readiness::{self, Check};
use crate::ondemand::status;
use crate::retrieval::shed::{self, Mode};

const GITHUB_REMAINING: &str = "ops:github_remaining";
const TRUST_FAILURES: &str = "ops:trust_failures";
/// The failed runs listed, the newest first.
const FAILED_LISTED: u64 = 50;

/// Jobs waiting, by queue.
#[derive(Debug, Default, Serialize)]
pub struct QueueDepth {
    pub indexing: u64,
    pub ondemand: u64,
    pub default: u64,
}

/// Library versions by where their run stands.
#[derive(Debug, Default, Serialize)]
pub struct Runs {
    pub queued: u64,
    pub indexing: u64,
    pub error: u64,
}

/// A run that failed, with its reason as `status::reason` shortens it.
#[derive(Debug, Serialize)]
pub struct FailedRun {
    pub slug: String,
    pub version: String,
    pub reason: String,
    /// An on-demand library's first run, which its next lookup tries again: it raises no alert.
    pub retried: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub queue_depth: QueueDepth,
    pub runs: Runs,
    /// How long the oldest job ready to run has waited.
    pub oldest_queued_seconds: u64,
    /// Workflow runs whose wake-up, or whose worker's lease, is over 15 minutes past, and running
    /// ones that never took a lease, which `workflow:recover` also wakes.
    pub overdue_runs: u64,
    /// 50 of the runs failed in the last 24 hours: those not [retried](FailedRun::retried) first,
    /// so on-demand lookups never hide an operator's failure, then the newest.
    pub failed_last_24h: Vec<FailedRun>,
    /// GitHub's API calls left this hour; `None` when GitHub has not answered the token this hour.
    pub github_remaining: Option<u32>,
    /// `lexical` while some server answers queries from full text alone ([`shed::lexical_since`]).
    pub shed: Mode,
    /// How long that has lasted.
    pub shed_seconds: u64,
    pub pending_reviews: u64,
    /// The libraries `LIBRARY_CAP` counts.
    pub libraries: u64,
    /// Tokens query embeddings have spent today, and `QUERY_EMBED_TOKENS_PER_DAY` (0: none).
    pub query_embed_tokens: u64,
    pub query_embed_token_budget: u64,
    /// Libraries the last daily trust recompute could not score.
    pub trust_failures: u64,
    /// The `/ready` checks degraded or failing, the embedder's aside, whose state the queries give.
    pub degraded_checks: Vec<&'static str>,
}

/// The server's work as it stands.
pub async fn snapshot() -> laravel::Result<Snapshot> {
    let now = laravel::now().timestamp();
    let mut queue_depth = QueueDepth::default();
    let mut oldest: Option<Timestamp> = None;
    let queues = db::query!(
        "SELECT queue, count(*) AS depth, min(available_at) FILTER (WHERE available_at <= {now}) AS oldest
         FROM jobs WHERE reserved_at IS NULL GROUP BY queue"
    )
    .select()
    .await?;
    for row in &queues {
        let since: Option<Timestamp> = row.try_get("oldest")?;
        oldest = oldest.into_iter().chain(since).min();
        let depth = match row.try_get::<String>("queue")?.as_str() {
            "indexing" => &mut queue_depth.indexing,
            "ondemand" => &mut queue_depth.ondemand,
            "default" => &mut queue_depth.default,
            _ => continue,
        };
        *depth = row.try_get("depth")?;
    }

    let mut runs = Runs::default();
    let states = db::query!(
        "SELECT state, count(*) AS versions FROM library_versions
         WHERE state IN ('queued', 'indexing', 'error') GROUP BY state"
    )
    .select()
    .await?;
    for row in &states {
        let versions = match row.try_get::<String>("state")?.as_str() {
            "queued" => &mut runs.queued,
            "indexing" => &mut runs.indexing,
            _ => &mut runs.error,
        };
        *versions = row.try_get("versions")?;
    }

    let failed_since = laravel::now().minus(24.hours()).timestamp();
    let failed_last_24h = db::query!(
        "SELECT l.slug, v.label, v.error, l.origin = 'on_demand' AND v.generation = 0 AS retried
         FROM library_versions v JOIN libraries l ON l.id = v.library_id
         WHERE v.state = 'error' AND v.updated_at >= {failed_since}
         ORDER BY retried, v.updated_at DESC, v.id DESC LIMIT {FAILED_LISTED}"
    )
    .select()
    .await?
    .iter()
    .map(|row| {
        Ok(FailedRun {
            slug: row.try_get("slug")?,
            version: row.try_get("label")?,
            reason: status::reason(row.try_get::<Option<String>>("error")?.as_deref()),
            retried: row.try_get("retried")?,
        })
    })
    .collect::<laravel::Result<_>>()?;

    let overdue_before = laravel::now().minus(15.minutes()).timestamp();
    let overdue_runs = db::query!(
        "SELECT count(*) FROM workflow_runs
         WHERE (status IN ('pending', 'waiting') AND wake_at <= {overdue_before})
            OR (status = 'running' AND (leased_until IS NULL OR leased_until <= {overdue_before}))"
    )
    .scalar::<u64>()
    .await?
    .unwrap_or(0);

    let lexical_since = shed::lexical_since().await?;
    let degraded_checks = readiness::check_without_embedder()
        .await?
        .into_iter()
        .filter(|(_, check)| matches!(check, Check::Degraded | Check::Failing))
        .map(|(name, _)| name)
        .collect();
    Ok(Snapshot {
        queue_depth,
        runs,
        oldest_queued_seconds: oldest.map_or(0, |since| seconds_between(since, now)),
        overdue_runs,
        failed_last_24h,
        github_remaining: cache::get(GITHUB_REMAINING).await?,
        shed: match lexical_since {
            Some(_) => Mode::Lexical,
            None => Mode::Normal,
        },
        shed_seconds: lexical_since.map_or(0, |since| seconds_between(since, now)),
        pending_reviews: Submission::query()
            .filter(Submission::state.eq(SubmissionState::PendingReview))
            .count()
            .await?,
        libraries: Library::counted().await?,
        query_embed_tokens: ai::query_tokens_today().await?,
        query_embed_token_budget: Limits::current().query_embed_tokens_per_day,
        trust_failures: cache::get(TRUST_FAILURES).await?.unwrap_or(0),
        degraded_checks,
    })
}

/// Keeps GitHub's count of the token's calls left until `resets_at` (Unix seconds), when GitHub
/// starts the hour over; for an hour without it.
pub async fn note_github_remaining(left: u32, resets_at: Option<i64>) {
    let now = laravel::now().timestamp().as_second();
    let kept = resets_at.map_or(3600, |at| (at - now).clamp(1, 3600));
    keep(GITHUB_REMAINING, left, kept.seconds()).await;
}

/// Keeps the count of libraries the daily trust recompute could not score, until the next one.
pub async fn note_trust_failures(failed: u64) {
    keep(TRUST_FAILURES, failed, 2.days()).await;
}

async fn keep(key: &str, figure: impl Serialize + Send + Sync, kept: laravel::time::Span) {
    if let Err(error) = cache::put(key, figure, kept).await {
        tracing::warn!(key, %error, "an operator's figure was not kept");
    }
}

fn seconds_between(since: Timestamp, now: Timestamp) -> u64 {
    u64::try_from(now.duration_since(since).as_secs()).unwrap_or(0)
}
