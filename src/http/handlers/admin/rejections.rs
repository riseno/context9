use laravel::prelude::*;
use laravel::validation::ValidRequest;

use super::{Decision, answer};
use crate::models::User;
use crate::submissions::review;

/// `POST /admin/submissions/{id}/rejection`
pub async fn store(
    Authenticated(operator): Authenticated<User>,
    Params(id): Params<u64>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let done = review::reject(&operator, id, &form.reason).await;
    answer(&request, done, "rejected", "is rejected")
}
