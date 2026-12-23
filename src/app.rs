use laravel::config::ai::Ai;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::Client;
use laravel::prelude::Json;
use laravel::rate_limit::TooManyAttempts;
use laravel::{Application, inertia, model};

use crate::http::handlers::{ApiError, RATE_LIMITED_TEXT, error_body};
use crate::http::middleware::{HandleInertiaRequests, example_middleware};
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
                .routes(|route| route.group(routes::mcp::routes))
                .health("/up");
        })
        .with_errors(|errors, _| {
            errors.render(|error: &ApiError, _request, status| {
                Some((status, error_body(error.code(), &error.to_string())))
            });
            errors.render(|_: &TooManyAttempts, request, status| match request.path() {
                "/mcp" => Some((status, Json(laravel_mcp::error(None, -32004, RATE_LIMITED_TEXT, None)))),
                path if path.starts_with("/api/") => Some((status, error_body("rate_limited", RATE_LIMITED_TEXT))),
                _ => None,
            });
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
