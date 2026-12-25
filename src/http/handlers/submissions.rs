use laravel::prelude::*;
use serde_json::{Value, json};

use super::{busy, error_body, rate_limited};
use crate::models::User;
use crate::submissions::{self, Submitted};

/// The largest submission body: a 300-character URL fits many times over.
pub const MAX_BODY_BYTES: usize = 4 * 1024;
const LISTED: u64 = 50;

#[laravel::input]
#[validate(authenticated)]
#[serde(rename_all = "camelCase")]
pub struct NewSubmission {
    #[validate(required, max_length(300))]
    repo_url: String,
}

/// `POST /api/v2/submissions`: a repository to index. The checks run in the request, the clone
/// never does.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewSubmission>,
) -> laravel::Result<Response> {
    let answer = |state: &str, slug: String| Json(json!({ "state": state, "libraryId": slug }));
    Ok(match submissions::submit(&user, &form.repo_url).await? {
        Submitted::Queued { slug } => answer("queued", slug).with_status(202),
        Submitted::PendingReview { slug } => answer("pending_review", slug).with_status(202),
        Submitted::Existing { slug } => answer("existing", slug).into_response(),
        Submitted::Rejected { reason } => error_body("rejected", &reason).with_status(422),
        Submitted::Throttled { retry_after_seconds } => rate_limited(retry_after_seconds),
        Submitted::Busy => busy(),
    })
}

/// `GET /api/v2/submissions`: the caller's own, newest first, as their libraries stand.
pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    Ok(Json(json!({ "submissions": listed(&user).await? })))
}

/// The user's newest submissions, as the API and the account page show them.
pub(crate) async fn listed(user: &User) -> laravel::Result<Vec<Value>> {
    Ok(submissions::listed(user, LISTED)
        .await?
        .into_iter()
        .map(|submission| {
            json!({
                "repoUrl": submission.repo_url,
                "libraryId": submission.slug,
                "state": submission.state,
                "reason": submission.reason,
                "createdAt": submission.created_at,
            })
        })
        .collect())
}
