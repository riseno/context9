use laravel::config::ai::Ai;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::Client;
use laravel::inertia::props;
use laravel::prelude::*;
use laravel::rate_limit::TooManyAttempts;
use laravel::{Application, inertia, model};
use serde_json::json;

use crate::http::handlers::{ApiError, RATE_LIMITED_TEXT, error_body};
use crate::http::middleware::{HandleInertiaRequests, add_security_headers, example_middleware, record_client_network};
use crate::models::User;
use crate::routes;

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
        })
        .with_migrations(migrations())
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<model::Users<User>>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .routes(|route| route.middleware(record_client_network).group(routes::mcp::routes))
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
        })
        .with_middleware(|middleware, _| {
            if let Ok(proxies) = std::env::var("TRUSTED_PROXIES") {
                if !proxies.is_empty() {
                    let cidrs: Vec<&str> = proxies.split(',').map(str::trim).collect();
                    middleware.trust_proxies(cidrs);
                }
            }

            middleware.web(|web| {
                web.append(record_client_network)
                    .append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware)
                    .append(add_security_headers);
            });

            middleware.api(|api| {
                api.append(record_client_network);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
