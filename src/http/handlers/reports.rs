use context9_core::LibraryId;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::validation::ValidRequest;
use serde_json::json;

use super::{ApiError, error_body, notice, rate_limited};
use crate::models::report::{self, ReportReason, Reported};
use crate::models::{Library, User};
use crate::ondemand::status;

/// The largest report body: 1,000 characters of four bytes each, and the rest.
pub const MAX_BODY_BYTES: usize = 8 * 1024;

#[laravel::input]
#[validate(authenticated)]
pub struct NewReport {
    #[validate(required, max_length(255))]
    slug: String,
    #[validate(required)]
    reason: ReportReason,
    #[validate(max_length(1000))]
    text: Option<String>,
}

#[laravel::query]
pub struct ReportParams {
    library: Option<String>,
}

/// `GET /report?library=`: the form for a report about the library, which shows its ID only, so a
/// library taken down shows nothing more of itself here than on its page.
pub async fn create(Query(params): Query<ReportParams>) -> laravel::Result<Page> {
    let id: LibraryId = params
        .library
        .unwrap_or_default()
        .trim()
        .parse()
        .map_err(|_| laravel::abort(404))?;
    let library = Library::first_where(Library::slug.eq(id.slug())).await?.or_abort(404)?;
    Ok(inertia::render("Report", props! { library => library.slug }))
}

/// `POST /api/v2/reports`, and the form's `POST /report`: a user's report about a library, for the
/// operator. The API answers in JSON; the form goes to the library's page once the report is in,
/// and back with why when it is not.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    input: ValidRequest<NewReport>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let reported = report::file(&user, &form.slug, form.reason, form.text.as_deref()).await?;
    if !request.expects_json() {
        return match reported {
            Reported::Received { slug } => {
                inertia::flash(
                    "status",
                    format!("Thank you: the report about {slug} is with the operator."),
                )?;
                Ok(Redirect::to(format!("/libraries{slug}")).into_response())
            }
            Reported::NotFound => notice("No library has this ID."),
            Reported::Rejected { reason } => notice(format!("The report was not sent: {reason}.")),
            Reported::Throttled { retry_after_seconds } => notice(format!(
                "No more reports are taken today. Try again in about {}.",
                status::minutes(retry_after_seconds)
            )),
        };
    }
    Ok(match reported {
        Reported::Received { slug } => Json(json!({ "state": "received", "libraryId": slug })).with_status(201),
        Reported::NotFound => return Err(ApiError::NotFound.into()),
        Reported::Rejected { reason } => error_body("rejected", &reason).with_status(422),
        Reported::Throttled { retry_after_seconds } => rate_limited(retry_after_seconds),
    })
}
