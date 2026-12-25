use std::net::{IpAddr, Ipv6Addr};

use laravel::context;
use laravel::http::{Next, middleware};
use laravel::prelude::*;
use serde_json::Value;

use crate::http::guards::KEY_ID;
use crate::models::feedback::network_hash;

/// Puts the caller's network (an IPv4 address or an IPv6 /48) in the context for the limits,
/// hidden from log lines. Reads no body, so `/mcp` still parses its own.
#[middleware]
pub async fn record_client_network(request: Request, next: Next) -> Response {
    context::add_hidden(CLIENT_NET, network_of(request.ip()));
    next.run(request).await
}

/// The network `ip` belongs to: an IPv4 address itself, an IPv6 address's /48.
pub fn network_of(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(addr) => addr.to_string(),
        IpAddr::V6(addr) => {
            let bits = u128::from(addr) & !(u128::MAX >> 48);
            format!("{}/48", Ipv6Addr::from(bits))
        }
    }
}

const CLIENT_NET: &str = "client_net";

/// The caller's network, as `record_client_network` stored it.
pub fn client_network() -> String {
    context::get_hidden::<String>(CLIENT_NET).unwrap_or_else(|| "unknown".to_owned())
}

/// The caller's network as anything kept names it, a rate limit's count among them: its keyed
/// hash, as the framework's own hash of a key would let an IPv4 address be searched for.
pub fn hashed_client_network() -> String {
    network_hash(&client_network())
}

/// Runs `work` with the caller's network and key out of the context, and puts them back after:
/// the queue stores the context's hidden values with every job and workflow run started in it.
/// A run started inside a database transaction is queued at commit, after they are back; no
/// request starts one so.
// ponytail: the values leave the context the whole request shares, so a lookup running beside
// the start in the same request would read no network; none does.
pub async fn without_caller<T>(work: impl IntoFuture<Output = T>) -> T {
    let saved = [CLIENT_NET, KEY_ID].map(|key| (key, context::get_hidden::<Value>(key)));
    for (key, _) in &saved {
        context::forget_hidden(key);
    }
    let output = work.await;
    for (key, value) in saved {
        if let Some(value) = value {
            context::add_hidden(key, value);
        }
    }
    output
}
