//! What the operator's status page shows of the server's work.

use serde::Serialize;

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
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub queue_depth: QueueDepth,
    pub runs: Runs,
    pub oldest_queued_seconds: u64,
    pub failed_last_24h: Vec<FailedRun>,
    /// GitHub's API calls left this hour; `None` before one answered.
    pub github_remaining: Option<u32>,
    /// `normal`, or `lexical` while embedding is shed.
    pub shed: &'static str,
}

/// The server's work as it stands.
// ponytail: reads nothing yet, so the status page shows zeros; reading the jobs table, the runs,
// GitHub's rate headers and the shed mode here fills it.
pub async fn snapshot() -> laravel::Result<Snapshot> {
    Ok(Snapshot {
        queue_depth: QueueDepth::default(),
        runs: Runs::default(),
        oldest_queued_seconds: 0,
        failed_last_24h: Vec::new(),
        github_remaining: None,
        shed: "normal",
    })
}
