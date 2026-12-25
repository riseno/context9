pub mod approvals;
pub mod disallowances;
pub mod rejections;
pub mod takedowns;

use std::collections::HashMap;

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::notice;
use crate::models::{Library, Report, Submission, SubmissionState, User, report};
use crate::observability::ops;
use crate::submissions::MAX_PENDING_REVIEW;
use crate::submissions::review::Refused;

const REPORTS_LISTED: u64 = 100;
/// The libraries added last, so the operator sees what lookups, registries' picks and approvals
/// brought in.
const RECENT_LISTED: u64 = 50;

/// What every moderation action but a takedown is sent.
#[laravel::input]
#[validate(authenticated)]
pub struct Decision {
    #[validate(required, max_length(500))]
    reason: String,
}

/// `GET /admin/queue`: the submissions waiting for review, oldest first, with what GitHub said of
/// each and who sent it; the newest reports; and the libraries added last. Each entry has its
/// library's flag count.
pub async fn queue() -> laravel::Result<Page> {
    let flagged = flag_counts().await?;
    let waiting = Submission::query()
        .filter(Submission::state.eq(SubmissionState::PendingReview))
        .order_by(Submission::id.asc())
        .limit(MAX_PENDING_REVIEW)
        .get()
        .await?;
    let ids: Vec<u64> = waiting.iter().filter_map(|submission| submission.user_id).collect();
    let submitters: HashMap<u64, String> = User::query()
        .filter(User::id.is_in(ids))
        .get()
        .await?
        .into_iter()
        .map(|user| (user.id, user.login))
        .collect();
    let pending: Vec<Value> = waiting
        .iter()
        .map(|submission| {
            json!({
                "id": submission.id,
                "repoUrl": submission.repo_url,
                "libraryId": submission.slug,
                "submitter": submission.user_id.and_then(|id| submitters.get(&id)),
                "stars": submission.stars,
                "license": submission.license,
                "flags": flagged(&submission.slug),
                "createdAt": submission.created_at,
            })
        })
        .collect();
    let reports: Vec<Value> = report::recent(REPORTS_LISTED)
        .await?
        .iter()
        .map(|report| listed(report, flagged(&report.slug)))
        .collect();
    let recent: Vec<Value> = Library::query()
        .order_by(Library::id.desc())
        .limit(RECENT_LISTED)
        .get()
        .await?
        .iter()
        .map(|library| {
            json!({
                "libraryId": library.slug,
                "title": library.title,
                "origin": library.origin,
                "state": library.state,
                "flags": flagged(&library.slug),
                "createdAt": library.created_at,
            })
        })
        .collect();
    Ok(inertia::render("Admin/Queue", props! { pending, reports, recent }))
}

/// `GET /admin/status`: the server's work as [`ops::snapshot`] has it.
pub async fn status() -> laravel::Result<Page> {
    Ok(inertia::render(
        "Admin/Status",
        props! { snapshot => ops::snapshot().await? },
    ))
}

/// `GET /admin/reports`: the newest reports, as JSON.
pub async fn reports() -> laravel::Result<Json<Value>> {
    let flagged = flag_counts().await?;
    let reports: Vec<Value> = report::recent(REPORTS_LISTED)
        .await?
        .iter()
        .map(|report| listed(report, flagged(&report.slug)))
        .collect();
    Ok(Json(json!({ "reports": reports })))
}

fn listed(report: &Report, flags: i64) -> Value {
    json!({
        "id": report.id,
        "libraryId": report.slug,
        "reason": report.reason,
        "text": report.text,
        "flags": flags,
        "createdAt": report.created_at,
    })
}

/// A library's count of what the screen found in its served documentation, by library ID.
// ponytail: reads every flagged library's counts; ceiling: tens of thousands of flagged
// libraries, then read only the listed IDs'.
async fn flag_counts() -> laravel::Result<impl Fn(&str) -> i64> {
    let rows = db::query!(
        "SELECT l.slug, sum(f.count)::bigint AS flags
         FROM library_flags f JOIN libraries l ON l.id = f.library_id
         GROUP BY l.slug"
    )
    .select()
    .await?;
    let counts = rows
        .iter()
        .map(|row| Ok((row.try_get::<String>("slug")?, row.try_get::<i64>("flags")?)))
        .collect::<laravel::Result<HashMap<_, _>>>()?;
    Ok(move |slug: &str| counts.get(slug).copied().unwrap_or(0))
}

/// `{state, libraryId}` to a client that wants JSON, else a redirect back with what was done as
/// the `status` flash. A refusal is its status and message as JSON, and the flash to a browser.
fn answer(request: &Request, done: laravel::Result<String>, state: &str, did: &str) -> laravel::Result<Response> {
    let wants_json = request.wants_json();
    match done {
        Ok(slug) if wants_json => Ok(Json(json!({ "state": state, "libraryId": slug })).into_response()),
        Ok(slug) => notice(format!("{slug} {did}.")),
        Err(error) if !wants_json && error.is::<Refused>() => notice(error.to_string()),
        Err(error) => Err(error),
    }
}
