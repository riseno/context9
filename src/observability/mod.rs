pub mod metrics;
pub mod ops;
pub mod readiness;

use laravel::context;

const ANSWERED_FROM_CACHE: &str = "answered_from_cache";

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
