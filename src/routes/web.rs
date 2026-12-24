use laravel::prelude::*;

use crate::http::handlers::{web_not_found, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    route.fallback(web_not_found);
}
