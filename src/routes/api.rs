use laravel::http::middleware::Throttle;
use laravel::prelude::*;
use serde_json::json;

use crate::http::handlers::{context, libs, repos};

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION })));

    let throttle = || Throttle::per_minute(60).bucket("api");
    route.get("/v2/libs/search", libs::search).middleware(throttle());
    route.get("/v2/context", context::show).middleware(throttle());
    route
        .post("/v2/add/repo/{provider}", repos::store)
        .middleware(Throttle::per_minute(10).bucket("add"));
}
