use laravel::auth::Authenticate;
use laravel::head::Head;
use laravel::http::middleware::{LimitBody, Throttle};
use laravel::prelude::*;

use crate::http::guards;
use crate::http::handlers::{account, admin, auth, keys, libraries, pages, reports, submissions, web_not_found};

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
        route.get("/funding", pages::funding).with_head(
            Head::new().title("Funding").description(
                "What running context9 costs a month, what covers it, and what more libraries would cost.",
            ),
        );
        route.get("/sponsors", pages::sponsors).with_head(
            Head::new()
                .title("Sponsors")
                .description("Who sponsors context9, the sponsorship tiers, and what sponsorship does not buy."),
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
            // Each POST spends the GitHub account's daily quota, as through the API.
            route
                .get("/submit", submissions::create)
                .with_head(Head::new().title("Submit a library"));
            route
                .post("/submit", submissions::store)
                .middleware(LimitBody::bytes(submissions::MAX_BODY_BYTES));
            route
                .get("/report", reports::create)
                .with_head(Head::new().title("Report a library"));
            route
                .post("/report", reports::store)
                .middleware(LimitBody::bytes(reports::MAX_BODY_BYTES));
        });

    route
        .prefix("/admin")
        .middleware((Authenticate, guards::operator, Throttle::per_minute(60).bucket("admin")))
        .group(|route| {
            route
                .get("/queue", admin::queue)
                .with_head(Head::new().title("Moderation queue"));
            route
                .get("/status", admin::status)
                .with_head(Head::new().title("Status"));
            route.get("/reports", admin::reports);
            route.post("/submissions/{id}/approval", admin::approvals::store);
            route.post("/submissions/{id}/rejection", admin::rejections::store);
            route.post("/libraries/{org}/{project}/disallowance", admin::disallowances::store);
            route.post("/takedowns", admin::takedowns::store);
        });

    route.fallback(web_not_found);
}
