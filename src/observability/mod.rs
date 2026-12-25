pub mod alerts;
pub mod backup;
pub mod metrics;
pub mod ops;
pub mod readiness;

use laravel::context;

const ANSWERED_FROM_CACHE: &str = "answered_from_cache";
const ROUTE: &str = "route";

/// Notes whether the response cache held the current request's answer, for its access line. The
/// last lookup counts, so a miss then answered from the degraded slots is a hit.
pub fn note_cache(hit: bool) {
    context::add_hidden(ANSWERED_FROM_CACHE, hit);
}

/// `hit` or `miss`, as the current request's last cache lookup went, or `none` without one.
pub fn cache_outcome() -> &'static str {
    match context::get_hidden::<bool>(ANSWERED_FROM_CACHE) {
        Some(true) => "hit",
        Some(false) => "miss",
        None => "none",
    }
}

/// Notes the template of the route the current request matched, for its metrics: the global
/// middleware that counts it runs before routing.
pub fn note_route(template: &str) {
    context::add_hidden(ROUTE, template);
}

/// The template of the route the current request matched, or `unmatched`.
pub fn route() -> String {
    context::get_hidden::<String>(ROUTE).unwrap_or_else(|| "unmatched".to_owned())
}
