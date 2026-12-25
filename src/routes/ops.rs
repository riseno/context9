use laravel::prelude::*;

use crate::http::handlers::ops;
use crate::http::middleware::record_route;

/// Outside the web and API groups: no session, cookie, in-flight gate or throttle, so a probe or
/// a scrape writes nothing and is answered while callers are turned away. `/ready`'s cost is
/// bounded where its outcomes are kept (`observability::readiness`); `/metrics` answers no one
/// without `METRICS_TOKEN`, and the bearer within 2 seconds.
pub fn routes(route: &mut Router) {
    route.middleware(record_route).group(|route| {
        route.get("/ready", ops::ready);
        route.get("/metrics", ops::metrics);
    });
}
