use laravel::prelude::*;
use laravel::validation::ValidRequest;

use super::answer;
use crate::models::User;
use crate::submissions::review;

#[laravel::input]
#[validate(authenticated)]
#[serde(rename_all = "camelCase")]
pub struct TakedownRequest {
    #[validate(required, max_length(500))]
    library_id: String,
    #[validate(required, max_length(500))]
    reason: String,
    /// Who asked, and where: an issue's URL, a report.
    #[validate(required, max_length(500))]
    requested_by: String,
}

/// `POST /admin/takedowns`
pub async fn store(
    Authenticated(operator): Authenticated<User>,
    input: ValidRequest<TakedownRequest>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let slug = form.library_id.to_lowercase();
    let done = review::takedown(&operator, &slug, &form.reason, &form.requested_by).await;
    answer(&request, done, "taken_down", "is taken down")
}
