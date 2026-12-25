use laravel::prelude::*;
use laravel::validation::ValidRequest;

use super::{Decision, answer};
use crate::models::User;
use crate::submissions::review;

/// `POST /admin/libraries/{org}/{project}/disallowance`: every library ID is two segments, so its `/`
/// needs no escaping.
pub async fn store(
    Authenticated(operator): Authenticated<User>,
    Params((org, project)): Params<(String, String)>,
    input: ValidRequest<Decision>,
) -> laravel::Result<Response> {
    let (form, request) = input.into_parts();
    let slug = format!("/{org}/{project}").to_lowercase();
    let done = review::disallow(&operator, &slug, &form.reason).await;
    answer(&request, done, "disallowed", "is disallowed")
}
