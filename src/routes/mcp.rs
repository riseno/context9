use laravel::auth::Authenticate;
use laravel::http::Method;
use laravel::prelude::*;

use crate::http::guards::ApiKeys;
use crate::http::handlers::mcp;
use crate::http::middleware::{inflight_gate, record_client_network, record_route, throttle_api};

pub fn routes(route: &mut Router) {
    route
        .middleware((record_route, inflight_gate, record_client_network))
        .group(|route| {
            route
                .post("/mcp", mcp::store)
                .middleware((Authenticate::via::<ApiKeys>().optional(), throttle_api));
            route.on(&[Method::GET, Method::DELETE], "/mcp", async || {
                StatusCode::METHOD_NOT_ALLOWED.with_header("allow", "POST")
            });
        });
}
