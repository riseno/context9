use laravel::prelude::*;

use crate::http::handlers::ops;

/// Outside the web and API groups: no session, cookie, in-flight gate or throttle, so a probe
/// writes nothing and is answered while callers are turned away. Its cost is bounded where its
/// outcomes are kept (`observability::readiness`).
pub fn routes(route: &mut Router) {
    route.get("/ready", ops::ready);
}
