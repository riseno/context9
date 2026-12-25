use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// Where a submission stands. `queued`, `pending_review` and `approved` are open: a library ID
/// has at most one open submission.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SubmissionState {
    /// A registry names the repository, so it was queued as an on-demand lookup would be.
    Queued,
    /// Waits for an operator.
    PendingReview,
    Approved,
    Rejected,
    Indexed,
    Failed,
    /// Approval refused it for the server's policy, or a repository GitHub did not show: not the
    /// repository's fault, so it may be submitted again.
    Refused,
}

/// A repository a signed-in user asked to have indexed.
#[model]
pub struct Submission {
    pub id: u64,
    /// `None` once the submitter's account is deleted.
    pub user_id: Option<u64>,
    /// The clone URL the submitted URL normalizes to.
    pub repo_url: String,
    /// The library ID the repository would have.
    pub slug: String,
    pub state: SubmissionState,
    /// Why it was rejected.
    pub reason: Option<String>,
    /// GitHub's stars and SPDX licence when the repository was checked; `None` off GitHub.
    pub stars: Option<i64>,
    pub license: Option<String>,
    pub library_id: Option<u64>,
    pub reviewed_by: Option<u64>,
    pub reviewed_at: Option<Timestamp>,
    pub created_at: Timestamp,
}
