use laravel::prelude::*;

use crate::http::handlers::{auth, web_not_found, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    route.middleware(auth::throttle_logins).group(|route| {
        route.get("/auth/github/redirect", auth::redirect);
        route.get("/auth/github/callback", auth::callback);
        route.post("/logout", auth::logout);
    });

    route.fallback(web_not_found);
}
