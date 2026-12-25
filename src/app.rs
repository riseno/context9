use laravel::auth::social::Provider;
use laravel::config::ai::Ai;
use laravel::foundation::ApplicationBuilder;
use laravel::head::Head;
use laravel::http::client::Client;
use laravel::inertia::props;
use laravel::prelude::*;
use laravel::rate_limit::TooManyAttempts;
use laravel::{Application, inertia, model};
use serde_json::json;

use crate::config::production::Production;
use crate::http::handlers::{ApiError, KEY_REQUIRED_TEXT, RATE_LIMITED_TEXT, error_body};
use crate::http::middleware::{
    HandleInertiaRequests, access_log, add_security_headers, example_middleware, inflight_gate, record_client_network,
};
use crate::models::User;
use crate::routes;
use crate::social::GitHub;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_config(|config, env| {
            let mut ai = Ai::from_env(env);
            crate::ai::register(&mut ai, env);
            config.set(ai);
        })
        .with_services(|app| {
            app.instance(Client::new().before_sending(crate::ai::lift_request_timeout));
            app.social().extend(Provider::GITHUB, |_| GitHub);
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_head(|head, _| {
            head.defaults(
                Head::new().title_template("%s · context9").description(
                    "Up-to-date documentation of open-source libraries, served to coding agents over MCP.",
                ),
            );
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .routes(routes::mcp::routes)
                .routes(routes::ops::routes)
                .health("/up");
        })
        .with_errors(|errors, _| {
            errors.render(|error: &ApiError, _request, status| {
                Some((status, error_body(error.code(), &error.to_string())))
            });
            errors.render(|limited: &TooManyAttempts, request, status| match request.path() {
                "/mcp" => {
                    Some((status, Json(laravel_mcp::error(None, -32004, RATE_LIMITED_TEXT, None))).into_response())
                }
                path if path.starts_with("/api/") => {
                    Some((status, error_body("rate_limited", RATE_LIMITED_TEXT)).into_response())
                }
                _ if request.expects_json() => None,
                _ => {
                    // The page says how long to wait, which a browser can't read from the header.
                    let wait = limited.retry_after();
                    let page = request.inertia()?.render(
                        "Error",
                        props! {
                            error => json!({ "status": status.as_u16(), "message": status.canonical_reason() }),
                            retryAfter => (wait.as_secs() + u64::from(wait.subsec_nanos() > 0)).max(1),
                        },
                    );
                    Some((status, page).into_response())
                }
            });
            // A guest on a keyed API route gets the framework's `{"message"}`; the API answers
            // every error as `{"error", "message"}`.
            errors.respond(|response, error, request| {
                match response.status() == StatusCode::UNAUTHORIZED
                    && request.path().starts_with("/api/")
                    && !error.is::<ApiError>()
                {
                    true => response
                        .with_body(error_body("unauthorized", KEY_REQUIRED_TEXT))
                        .with_header("WWW-Authenticate", "Bearer"),
                    false => response,
                }
            });
        })
        .with_middleware(|middleware, config| {
            middleware.prepend(access_log);
            let proxies = &config.section::<Production>().trusted_proxies;
            if !proxies.is_empty() {
                // A malformed list trusts no proxy instead of panicking, so `config:check` can
                // name it and a production start refuses it.
                let _ = middleware.try_trust_proxies(proxies);
            }

            middleware.web(|web| {
                web.prepend(inflight_gate)
                    .append(record_client_network)
                    .append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware)
                    .append(add_security_headers);
            });

            middleware.api(|api| {
                api.prepend(inflight_gate).append(record_client_network);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
