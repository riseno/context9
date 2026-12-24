use laravel::auth::Authenticate;
use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::handlers::{account, auth, keys, web_not_found, welcome};

pub fn routes(route: &mut Router) {
    route.get("/", welcome::show);

    route.middleware(auth::throttle_logins).group(|route| {
        route.get("/auth/github/redirect", auth::redirect);
        route.get("/auth/github/callback", auth::callback);
        route.post("/logout", auth::logout);
    });

    route
        .middleware((Authenticate, Throttle::per_minute(60).bucket("account")))
        .group(|route| {
            route.get("/account", account::show);
            // Each key made is a row that stays once revoked. Revoking stays open, for a leaked key.
            route
                .post("/account/keys", keys::store)
                .middleware(Throttle::per_hour(20).bucket("keys"));
            route.delete("/account/keys/{id}", keys::destroy);
        });

    route.fallback(web_not_found);
}
