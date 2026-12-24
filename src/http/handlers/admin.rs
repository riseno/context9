use laravel::inertia;
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::{Value, json};

use crate::models::{User, report};
use crate::submissions::review::{self, Refused};

const REPORTS_LISTED: u64 = 100;

#[laravel::input]
#[validate(authenticated)]
pub struct Decision {
    #[validate(required, max_length(500))]
    reason: String,
}

#[laravel::input]
#[validate(authenticated)]
#[serde(rename_all = "camelCase")]
pub struct TakedownRequest {
    #[validate(required, max_length(500))]
    reason: String,
    /// Who asked, and where: an issue's URL, a report.
    #[validate(required, max_length(500))]
    requested_by: String,
}

/// `POST /admin/submissions/{id}/approve`
pub async fn approve(
    Authenticated(operator): Authenticated<User>,
    Params(id): Params<u64>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let done = review::approve(&operator, id, &form.reason).await;
    answer(&request, done, "approved", "is approved and queued")
}

/// `POST /admin/submissions/{id}/reject`
pub async fn reject(
    Authenticated(operator): Authenticated<User>,
    Params(id): Params<u64>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let done = review::reject(&operator, id, &form.reason).await;
    answer(&request, done, "rejected", "is rejected")
}

/// `POST /admin/libraries/{org}/{project}/disallow`: every library ID is two segments, so its `/`
/// needs no escaping.
pub async fn disallow(
    Authenticated(operator): Authenticated<User>,
    Params(id): Params<(String, String)>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let done = review::disallow(&operator, &slug(id), &form.reason).await;
    answer(&request, done, "disallowed", "is disallowed")
}

/// `POST /admin/libraries/{org}/{project}/takedown`
pub async fn takedown(
    Authenticated(operator): Authenticated<User>,
    Params(id): Params<(String, String)>,
    input: ValidRequest<TakedownRequest>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let done = review::takedown(&operator, &slug(id), &form.reason, &form.requested_by).await;
    answer(&request, done, "taken_down", "is taken down")
}

/// `GET /admin/reports`: the newest reports, as JSON.
pub async fn reports() -> laravel::Result<Json<Value>> {
    let reports: Vec<Value> = report::recent(REPORTS_LISTED)
        .await?
        .into_iter()
        .map(|report| {
            json!({
                "id": report.id,
                "libraryId": report.slug,
                "reason": report.reason,
                "text": report.text,
                "createdAt": report.created_at,
            })
        })
        .collect();
    Ok(Json(json!({ "reports": reports })))
}

fn slug((org, project): (String, String)) -> String {
    format!("/{org}/{project}").to_lowercase()
}

/// `{state, libraryId}` to a client that wants JSON, else a redirect back with what was done as
/// the `status` flash. A refusal is its status and message as JSON, and the flash to a browser.
fn answer(request: &Request, done: laravel::Result<String>, state: &str, did: &str) -> laravel::Result<Response> {
    let wants_json = request.wants_json();
    match done {
        Ok(slug) if wants_json => Ok(Json(json!({ "state": state, "libraryId": slug })).into_response()),
        Ok(slug) => {
            inertia::flash("status", format!("{slug} {did}."))?;
            Ok(Redirect::back().into_response())
        }
        Err(error) if !wants_json && error.is::<Refused>() => {
            inertia::flash("status", error.to_string())?;
            Ok(Redirect::back().into_response())
        }
        Err(error) => Err(error),
    }
}
