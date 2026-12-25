use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::{Value, json};

use super::{busy, error_body, notice, rate_limited};
use crate::config::ondemand::OnDemand;
use crate::models::User;
use crate::ondemand::status;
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

/// `GET /submit`: the form, and how many of the day's submissions the user has left.
pub async fn create(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    Ok(inertia::render(
        "Submit",
        props! { remainingToday => submissions::remaining_today(&user).await? },
    ))
}

/// `POST /api/v2/submissions`, and the form's `POST /submit`: a repository to index. The checks
/// run in the request, the clone never does. The API answers in JSON; the form goes back with the
/// answer as its notice.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    input: ValidRequest<NewSubmission>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let submitted = submissions::submit(&user, &form.repo_url).await?;
    if !request.expects_json() {
        return notice(said(&submitted));
    }
    let answer = |state: &str, slug: String| Json(json!({ "state": state, "libraryId": slug }));
    Ok(match submitted {
        Submitted::Queued { slug } => answer("queued", slug).with_status(202),
        Submitted::PendingReview { slug } => answer("pending_review", slug).with_status(202),
        Submitted::Existing { slug } => answer("existing", slug).into_response(),
        Submitted::Rejected { reason } => error_body("rejected", &reason).with_status(422),
        Submitted::Throttled { retry_after_seconds } => rate_limited(retry_after_seconds),
        Submitted::Busy => busy(),
    })
}

/// The form's notice of what became of a submission.
fn said(submitted: &Submitted) -> String {
    match submitted {
        Submitted::Queued { slug } => format!("{slug} is queued for indexing."),
        Submitted::PendingReview { slug } => format!("{slug} is waiting for an operator's review."),
        Submitted::Existing { slug } => format!("{slug} is already listed."),
        Submitted::Rejected { reason } => format!("The repository cannot be indexed: {reason}."),
        Submitted::Throttled { retry_after_seconds } => format!(
            "You have used today's submissions. Try again in about {}.",
            status::minutes(*retry_after_seconds)
        ),
        Submitted::Busy => format!(
            "context9 cannot check submissions just now. Try again in about {}.",
            status::minutes(OnDemand::current().eta_seconds)
        ),
    }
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
