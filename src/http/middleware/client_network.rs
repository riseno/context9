use std::net::{IpAddr, Ipv6Addr};

use laravel::http::{Next, middleware};
use laravel::prelude::*;

/// Puts the caller's network (an IPv4 address or an IPv6 /48) and address in the context for the
/// on-demand quota and the feedback limits, hidden from log lines. Reads no body, so `/mcp` still
/// parses its own.
#[middleware]
pub async fn record_client_network(request: Request, next: Next) -> Response {
    let network = match request.ip() {
        IpAddr::V4(addr) => addr.to_string(),
        IpAddr::V6(addr) => {
            let bits = u128::from(addr) & !(u128::MAX >> 48);
            format!("{}/48", Ipv6Addr::from(bits))
        }
    };
    laravel::context::add_hidden("client_net", network);
    laravel::context::add_hidden("client_ip", request.ip().to_string());
    next.run(request).await
}

/// The caller's network, as `record_client_network` stored it.
pub fn client_network() -> String {
    laravel::context::get_hidden::<String>("client_net").unwrap_or_else(|| "unknown".to_owned())
}
