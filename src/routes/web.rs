use laravel::auth::Authenticate;
use laravel::head::Head;
use laravel::http::middleware::Throttle;
use laravel::prelude::*;

use crate::http::guards;
use crate::http::handlers::{account, admin, auth, keys, libraries, pages, web_not_found};

pub fn routes(route: &mut Router) {
    route.middleware(pages::throttle_pages).group(|route| {
        route.get("/", pages::home).with_head(
            Head::new()
                .exact_title("context9 · library docs for coding agents")
                .description("Search the libraries context9 serves and connect your coding agent to it over MCP."),
        );
        route.get("/about", pages::about).with_head(
            Head::new()
                .title("About")
                .description("What context9 is, what it indexes, how its limits work, and what logging in is for."),
        );
        route.get("/takedown", pages::takedown).with_head(
            Head::new()
                .title("Takedown policy")
                .description("How the owner of a project has its documentation removed from context9."),
        );
        route.get("/libraries", libraries::index).with_head(
            Head::new()
                .title("Libraries")
                .description("Search the libraries context9 serves to coding agents."),
        );
        route.get("/libraries/{*slug}", libraries::show);
        route.get("/login", auth::login).with_head(
            Head::new()
                .title("Log in")
                .description("Log in with GitHub to make an API key or to submit a library."),
        );
    });

    route.middleware(auth::throttle_logins).group(|route| {
        route.get("/auth/github/redirect", auth::redirect);
        route.get("/auth/github/callback", auth::callback);
        route.post("/logout", auth::logout);
    });

    route
        .middleware((Authenticate, Throttle::per_minute(60).bucket("account")))
        .group(|route| {
            route
                .get("/account", account::show)
                .with_head(Head::new().title("Account"));
            // Each key made is a row that stays once revoked. Revoking stays open, for a leaked key.
            route
                .post("/account/keys", keys::store)
                .middleware(Throttle::per_hour(20).bucket("keys"));
            route.delete("/account/keys/{id}", keys::destroy);
            route.post("/account/delete", account::destroy);
        });

    route
        .prefix("/admin")
        .middleware((Authenticate, guards::operator, Throttle::per_minute(60).bucket("admin")))
        .group(|route| {
            route.get("/reports", admin::reports);
            route.post("/submissions/{id}/approve", admin::approve);
            route.post("/submissions/{id}/reject", admin::reject);
            route.post("/libraries/{org}/{project}/disallow", admin::disallow);
            route.post("/libraries/{org}/{project}/takedown", admin::takedown);
        });

    route.fallback(web_not_found);
}
