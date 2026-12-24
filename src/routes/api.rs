use laravel::auth::Authenticate;
use laravel::http::middleware::{LimitBody, Throttle};
use laravel::prelude::*;
use serde_json::json;

use crate::http::guards::ApiKeys;
use crate::http::handlers::{context, feedback, libs, not_found, refresh, reports, repos, submissions, webhooks};
use crate::http::middleware::throttle_api;

pub fn routes(route: &mut Router) {
    route.get("/version", async || Json(json!({ "laravel": laravel::VERSION })));

    // The key guard runs first, so the throttle counts a key's calls by key.
    let caller = || (Authenticate::via::<ApiKeys>().optional(), throttle_api);
    route.get("/v2/libs/search", libs::search).middleware(caller());
    route.get("/v2/context", context::show).middleware(caller());
    route
        .post("/v2/feedback", feedback::store)
        .middleware(feedback::feedback_enabled)
        .middleware(caller())
        .middleware(LimitBody::bytes(feedback::MAX_BODY_BYTES));
    // A key's holder only: a browser submits through a web route, which has a session and CSRF.
    let member = || (Authenticate::via::<ApiKeys>(), throttle_api);
    route.get("/v2/submissions", submissions::index).middleware(member());
    route
        .post("/v2/submissions", submissions::store)
        .middleware(member())
        .middleware(LimitBody::bytes(submissions::MAX_BODY_BYTES));
    route
        .post("/v2/reports", reports::store)
        .middleware(member())
        .middleware(LimitBody::bytes(reports::MAX_BODY_BYTES));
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
