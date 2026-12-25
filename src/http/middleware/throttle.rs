use laravel::http::{Next, middleware};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit, Quota};

use super::client_network::hashed_client_network;
use crate::config::limits::Limits;
use crate::http::guards::KeyId;

/// Counts a call to a public route against its caller, in the route's own bucket: a key's at
/// `LIMIT_KEY_PER_MINUTE`, anyone else's by client network at `LIMIT_ANON_PER_MINUTE`. It runs
/// after the key guard, which knows the key and spends the network's count for a key it refuses.
#[middleware]
pub async fn throttle_api(request: Request, next: Next) -> laravel::Result<Response> {
    let quota = match request.extension::<KeyId>() {
        Some(KeyId(id)) => spend(&request, &format!("key:{id}"), Limits::current().key_per_minute).await?,
        None => spend_as_network(&request).await?,
    };
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert("x-ratelimit-limit", quota.limit().into());
    headers.insert("x-ratelimit-remaining", quota.remaining().into());
    Ok(response)
}

/// One call against the caller's network's count for the route: an anonymous call, or one with a
/// key the guard refused, so guessing keys is throttled as any call is.
pub async fn spend_as_network(request: &Request) -> laravel::Result<Quota> {
    spend(
        request,
        &format!("net:{}", hashed_client_network()),
        Limits::current().anon_per_minute,
    )
    .await
}

/// One call by `caller` in the route's bucket, the last segment of its path (`search`, `context`,
/// `feedback`, `mcp`, `submissions`), or a `429` past `per_minute`. `Throttle` is not used because
/// its count's key is its own, and the guard has to spend the same count.
async fn spend(request: &Request, caller: &str, per_minute: u32) -> laravel::Result<Quota> {
    let bucket = request
        .current_route()
        .and_then(|route| route.uri().rsplit('/').next())
        .unwrap_or_default();
    let limit = Limit::per_minute(per_minute.max(1));
    Ok(rate_limit::attempt(&format!("api:{bucket}|{caller}"), limit).await??)
}
