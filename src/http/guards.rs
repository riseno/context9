use laravel::auth::RequestGuard;
use laravel::container::singleton;
use laravel::prelude::*;

use crate::http::handlers::ApiError;
use crate::models::{User, api_key};

/// The id of the key a request authenticated with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyId(pub u64);

/// Authenticates `Authorization: Bearer ctx9sk-…`. Any other bearer token is no key, so a client
/// sending another service's token still reads anonymously; a `ctx9sk-` key that is unknown or
/// revoked is refused, so its holder notices.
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
            return Err(laravel::Error::from(ApiError::UnknownKey).with_header("WWW-Authenticate", "Bearer"));
        };
        request.extensions_mut().insert(KeyId(key.id));
        Ok(Some(user))
    }
}
