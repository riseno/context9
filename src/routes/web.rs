use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::{auth, web_not_found, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    // A callback with a valid state costs a token exchange and a profile read at GitHub.
    route
        .middleware(Throttle::per_minute(10).bucket("auth"))
        .group(|route| {
            route.get("/auth/github/redirect", auth::redirect);
            route.get("/auth/github/callback", auth::callback);
            route.post("/logout", auth::logout);
        });

    route.fallback(web_not_found);
}
