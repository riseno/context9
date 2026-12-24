use laravel::auth::{Auth, RequestGuard};
use laravel::container::singleton;
use laravel::http::{Next, middleware};
use laravel::prelude::*;

use crate::config::production::Production;
use crate::http::handlers::ApiError;
use crate::http::middleware::throttle;
use crate::models::{User, api_key};

/// The id of the key a request authenticated with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyId(pub u64);

/// Authenticates `Authorization: Bearer ctx9sk-…`. Any other bearer token is no key, so a client
/// sending another service's token still reads anonymously; a `ctx9sk-` key that is unknown or
/// revoked is refused, so its holder notices, and counted against the caller's network.
#[singleton]
pub struct ApiKeys;

impl RequestGuard for ApiKeys {
    type User = User;

    async fn user(&self, request: &mut Request) -> laravel::Result<Option<User>> {
        let Some(token) = request
            .bearer_token()
            .filter(|token| token.starts_with(api_key::PREFIX))
        else {
            return Ok(None);
        };
        let Some((key, user)) = api_key::find_active(token).await? else {
            throttle::spend_as_network(request).await?;
            return Err(laravel::Error::from(ApiError::UnknownKey).with_header("WWW-Authenticate", "Bearer"));
        };
        request.extensions_mut().insert(KeyId(key.id));
        laravel::context::add_hidden(KEY_ID, key.id);
        Ok(Some(user))
    }
}

pub(crate) const KEY_ID: &str = "api_key_id";

/// The key the current request authenticated with, for code that has no request.
pub fn current_key() -> Option<KeyId> {
    laravel::context::get_hidden(KEY_ID).map(KeyId)
}

/// Lets through a signed-in user whose GitHub id is in `OPERATOR_GITHUB_IDS`, read on each request
/// and never kept in the session, so an id taken off the list stops at its first request after the
/// restart; anyone else signed in gets a `403`. It runs after `Authenticate`, which sends a guest
/// to sign in.
#[middleware]
pub async fn operator(auth: Auth<User>, request: Request, next: Next) -> laravel::Result<Response> {
    let config = laravel::config();
    let operators = &config.section::<Production>().operator_github_ids;
    let user = auth.user().await?;
    laravel::abort_unless(
        user.is_some_and(|user| operators.contains(&user.github_id.to_string())),
        403,
    )?;
    Ok(next.run(request).await)
}
