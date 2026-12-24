use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel::prelude::*;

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
