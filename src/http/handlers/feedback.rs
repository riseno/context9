use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde_json::json;

use super::{ApiError, not_found, rate_limited};
use crate::config::feedback::Feedback;
use crate::models::feedback::{self, Rating, Recorded};

/// The largest rating body: a 1,000-character comment and the other fields fit many times over.
pub const MAX_BODY_BYTES: usize = 16 * 1024;

/// Answers as an unknown path while feedback is off, before the body is read or validated.
#[middleware]
pub async fn feedback_enabled(request: Request, next: Next) -> Response {
    match Feedback::current().enabled {
        true => next.run(request).await,
        false => not_found().await,
    }
}

/// `POST /api/v2/feedback`: an agent's rating of a served library's documentation.
pub async fn store(Valid(rating): Valid<Rating>) -> laravel::Result<Response> {
    match feedback::record(rating, "api").await? {
        Recorded::Yes => Ok(Json(json!({ "recorded": true })).into_response()),
        Recorded::NotFound => Err(ApiError::NotFound.into()),
        Recorded::Limited { retry_after_seconds } => Ok(rate_limited(retry_after_seconds)),
    }
}
