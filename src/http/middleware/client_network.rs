use laravel::http::{Next, middleware};
use laravel::prelude::*;

/// Puts the caller's network (an IPv4 address or an IPv6 /64) and address in the context for the
/// on-demand quota and the feedback limits, hidden from log lines. Reads no body, so `/mcp` still
/// parses its own.
#[middleware]
pub async fn record_client_network(request: Request, next: Next) -> Response {
    laravel::context::add_hidden("client_net", request.ip_network());
    laravel::context::add_hidden("client_ip", request.ip().to_string());
    next.run(request).await
}
