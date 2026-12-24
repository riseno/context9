use laravel::http::Method;
use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::mcp;
use crate::http::middleware::record_client_network;

pub fn routes(route: &mut Router) {
    route.middleware(record_client_network).group(|route| {
        route
            .post("/mcp", mcp::store)
            .middleware(Throttle::per_minute(60).bucket("mcp"));
        route.on(&[Method::GET, Method::DELETE], "/mcp", async || {
            StatusCode::METHOD_NOT_ALLOWED.with_header("allow", "POST")
        });
    });
}
