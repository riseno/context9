//! What the operator is told without asking (`docs/ops/RUNBOOK.md`, "Metrics and alerts"):
//! `alerts:check` posts each rule that holds to `ALERT_WEBHOOK_URL`, once in 6 hours; `backup_failed`
//! is posted by `backup:run` itself.
//! `docs/ops/alerts.yml` holds the same rules, but `/ready`'s, for a Prometheus of the operator's.

use laravel::cache;
use laravel::http::client;
use laravel::time::ToSpan;
use serde_json::json;

use crate::config::production::Production;
use crate::observability::ops::Snapshot;
use crate::retrieval::shed::Mode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    QueuedRunOld,
    QueueDeep,
    RunFailed,
    RunsOverdue,
    GitHubRateLow,
    QueriesLexical,
    ReadyDegraded,
    BackupFailed,
    QueryBudgetLow,
}

impl Alert {
    /// The rule's name, as the webhook is sent it.
    pub fn rule(self) -> &'static str {
        match self {
            Self::QueuedRunOld => "queued_run_old",
            Self::QueueDeep => "queue_deep",
            Self::RunFailed => "run_failed",
            Self::RunsOverdue => "runs_overdue",
            Self::GitHubRateLow => "github_rate_low",
            Self::QueriesLexical => "queries_lexical",
            Self::ReadyDegraded => "ready_degraded",
            Self::BackupFailed => "backup_failed",
            Self::QueryBudgetLow => "query_budget_low",
        }
    }

    /// What holds, in words that never change, so no post names a library, a host or a secret.
    pub fn text(self) -> &'static str {
        match self {
            Self::QueuedRunOld => "a job has waited in a queue for over 30 minutes.",
            Self::QueueDeep => "a queue holds more jobs than ALERT_QUEUE_DEPTH.",
            Self::RunFailed => "a run failed in the last 24 hours; /admin/status lists it.",
            Self::RunsOverdue => "a workflow run has been overdue for over 15 minutes, or runs without a lease.",
            Self::GitHubRateLow => "fewer than 200 GitHub API calls are left this hour.",
            Self::QueriesLexical => {
                "for over 10 minutes, at least one query every 2 minutes was answered from full text alone."
            }
            Self::ReadyDegraded => "/ready reports a check degraded or failing.",
            Self::BackupFailed => "the off-platform backup failed or timed out; the logs have its error.",
            Self::QueryBudgetLow => {
                "over 80% of the day's QUERY_EMBED_TOKENS_PER_DAY is spent; past it queries are answered from full text until midnight UTC."
            }
        }
    }
}

/// Every rule that holds of `snapshot`.
pub fn evaluate(snapshot: &Snapshot) -> Vec<Alert> {
    let depth = &snapshot.queue_depth;
    let deepest = depth.indexing.max(depth.ondemand).max(depth.default);
    [
        (snapshot.oldest_queued_seconds > 30 * 60, Alert::QueuedRunOld),
        (
            deepest > laravel::config().section::<Production>().alert_queue_depth,
            Alert::QueueDeep,
        ),
        (
            snapshot.failed_last_24h.iter().any(|run| !run.retried),
            Alert::RunFailed,
        ),
        (snapshot.overdue_runs > 0, Alert::RunsOverdue),
        (
            snapshot.github_remaining.is_some_and(|left| left < 200),
            Alert::GitHubRateLow,
        ),
        (
            snapshot.shed == Mode::Lexical && snapshot.shed_seconds > 10 * 60,
            Alert::QueriesLexical,
        ),
        (!snapshot.degraded_checks.is_empty(), Alert::ReadyDegraded),
        (
            snapshot.query_embed_token_budget > 0
                && snapshot.query_embed_tokens.saturating_mul(5) >= snapshot.query_embed_token_budget.saturating_mul(4),
            Alert::QueryBudgetLow,
        ),
    ]
    .into_iter()
    .filter_map(|(holds, alert)| holds.then_some(alert))
    .collect()
}

/// Posts `alert` to `ALERT_WEBHOOK_URL`, within 5 seconds, unless it was in the last 6 hours or
/// the URL is unset; says whether it did. The body is JSON with the rule and its text as `text`
/// (Slack) and `content` (Discord); ntfy shows it whole. A failed post is tried again at the next
/// check.
pub async fn notify(alert: Alert) -> laravel::Result<bool> {
    let url = laravel::config().section::<Production>().alert_webhook_url.clone();
    if url.is_empty() {
        return Ok(false);
    }
    let posted = format!("alerts:{}", alert.rule());
    if !cache::add(&posted, true, 6.hours()).await? {
        return Ok(false);
    }
    let text = format!("context9: {}", alert.text());
    let sent = client::post(&url)
        .redact_url()
        .timeout(5.seconds())
        .json(json!({ "alert": alert.rule(), "text": text, "content": text }))
        .ensure_successful()
        .await;
    if let Err(error) = sent {
        cache::forget(&posted).await?;
        return Err(error.into());
    }
    Ok(true)
}
