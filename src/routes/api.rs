use laravel::auth::Authenticate;
use laravel::http::middleware::{LimitBody, Throttle};
use laravel::prelude::*;
use serde_json::json;

use crate::http::guards::ApiKeys;
use crate::http::handlers::{context, feedback, libs, not_found, refresh, repos, webhooks};

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION })));

    // The throttle runs before the key guard, so a refused key spends the caller's quota.
    let throttle = || Throttle::per_minute(60).bucket("api");
    let key = || Authenticate::via::<ApiKeys>().optional();
    route
        .get("/v2/libs/search", libs::search)
        .middleware(throttle())
        .middleware(key());
    route
        .get("/v2/context", context::show)
        .middleware(throttle())
        .middleware(key());
    route
        .post("/v2/feedback", feedback::store)
        .middleware(feedback::feedback_enabled)
        .middleware(Throttle::per_minute(60).bucket("feedback"))
        .middleware(key())
        .middleware(LimitBody::bytes(feedback::MAX_BODY_BYTES));
    route
        .post("/v2/add/repo/{provider}", repos::store)
        .middleware(Throttle::per_minute(10).bucket("add"));
    route
        .post("/v2/refresh", refresh::store)
        .middleware(Throttle::per_minute(10).bucket("refresh"));
    route
        .post("/v2/webhooks/github", webhooks::github)
        .middleware(Throttle::per_minute(60).bucket("webhook"))
        .middleware(LimitBody::bytes(webhooks::MAX_BODY_BYTES));

    route.fallback(not_found);
}
