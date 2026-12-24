use laravel::prelude::*;
use serde_json::json;

use super::{ApiError, error_body, rate_limited};
use crate::models::User;
use crate::models::report::{self, ReportReason, Reported};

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

/// `POST /api/v2/reports`: a key holder's report about a library, for the operator.
pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<NewReport>,
) -> laravel::Result<Response> {
    Ok(
        match report::file(&user, &form.slug, form.reason, form.text.as_deref()).await? {
            Reported::Received { slug } => Json(json!({ "state": "received", "libraryId": slug })).with_status(201),
            Reported::NotFound => return Err(ApiError::NotFound.into()),
            Reported::Rejected { reason } => error_body("rejected", &reason).with_status(422),
            Reported::Throttled { retry_after_seconds } => rate_limited(retry_after_seconds),
        },
    )
}
