pub mod client_network;
mod handle_inertia_requests;
mod security_headers;
pub mod throttle;

use std::time::Instant;

use laravel::http::{Next, middleware};
use laravel::prelude::*;

pub use client_network::record_client_network;
pub use handle_inertia_requests::HandleInertiaRequests;
pub use security_headers::add_security_headers;
pub use throttle::throttle_api;

use crate::http::guards::current_key;
use crate::http::handlers::{BUSY_TEXT, error_body};
use crate::models::api_key;
use crate::models::feedback::network_hash;
use crate::observability::{self, metrics};
use crate::retrieval::shed;

/// What a turned-away caller waits, in seconds.
const BUSY_RETRY_AFTER: &str = "5";

/// Notes the matched route's template for the request's count in `/metrics` (`access_log` counts
/// it): first in the web and API groups, on `/mcp` and on `src/routes/ops.rs`' routes.
#[middleware]
pub async fn record_route(request: Request, next: Next) -> Response {
    if let Some(route) = request.current_route() {
        observability::note_route(route.uri());
    }
    next.run(request).await
}

/// Turns a request away with a `503` while too many are in flight: an anonymous one past
/// `SHED_MAX_INFLIGHT`, one with a key past twice that. First after `record_route` in the web and
/// API groups and on `/mcp`, so a request turned away reads no session, key or quota, and spends
/// none; `/up`, `/ready` and `/metrics` (`src/routes/ops.rs`) are outside them, so health checks
/// and scrapes always get through. A key
/// is told by its prefix here, so a forged key buys the keyed headroom, though only a 401 from the
/// guard after: `docs/m5/LOADTEST.md` says why that is accepted. Marks an answer made by full
/// text alone, for the API and MCP alike.
#[middleware]
pub async fn inflight_gate(request: Request, next: Next) -> laravel::Result<Response> {
    let keyed = request
        .bearer_token()
        .is_some_and(|token| token.starts_with(api_key::PREFIX));
    let Some(_admitted) = shed::admit(keyed).await? else {
        return Ok(busy(request.path()));
    };
    let response = next.run(request).await;
    Ok(match shed::answered_lexically() {
        true => response.with_header("x-context9-degraded", "lexical"),
        false => response,
    })
}

/// The `503` for `path`, shaped like the throttle's `429` there.
fn busy(path: &str) -> Response {
    let response = match path {
        "/mcp" => Json(laravel_mcp::error(None, -32005, BUSY_TEXT, None)).into_response(),
        path if path.starts_with("/api/") => error_body("busy", BUSY_TEXT).into_response(),
        _ => BUSY_TEXT.into_response(),
    };
    response.with_status(503).with_header("retry-after", BUSY_RETRY_AFTER)
}

/// One `access` line per request (`docs/ops/RUNBOOK.md`, "Logs"): its status and time, whether a
/// key authenticated it, how the response cache and the embedder answered it, and the first 16
/// hex digits of its network's keyed hash, so one network's lines correlate while none names it.
/// The id, method, path and route template come with the request the line is written in; nothing
/// else the caller sent is logged. First of the global middleware, so a request turned away, or
/// matching no route, has its line, and its count in `/metrics`, too.
// ponytail: a request whose client leaves before its response is ready has no line; the
// framework's `laravel::request` line, debug outside local, records it as a 499.
#[middleware]
pub async fn access_log(request: Request, next: Next) -> Response {
    let client = network_hash(&client_network::network_of(request.ip()));
    let started = Instant::now();
    let response = next.run(request).await;
    let (status, keyed) = (response.status().as_u16(), current_key().is_some());
    metrics::count_request(observability::route(), keyed, status);
    tracing::info!(
        target: "access",
        status,
        duration_ms = started.elapsed().as_micros() as f64 / 1000.0,
        key = keyed,
        cache = observability::cache_outcome(),
        degraded = shed::answered_lexically(),
        client = &client[..16],
        "request"
    );
    response
}

#[middleware]
pub async fn example_middleware(request: Request, next: Next) -> Response {
    next.run(request).await
}
