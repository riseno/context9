use laravel::prelude::*;

use crate::http::handlers::{not_found, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    route.fallback(not_found);
}
