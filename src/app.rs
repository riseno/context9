use laravel::foundation::ApplicationBuilder;
use laravel::rate_limit::TooManyAttempts;
use laravel::{Application, inertia, model};

use crate::http::handlers::{ApiError, RATE_LIMITED_TEXT, error_body};
use crate::http::middleware::{HandleInertiaRequests, example_middleware};
use crate::models::User;
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(laravel_ai::AiServiceProvider);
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
                .health("/up");
        })
        .with_errors(|errors, _| {
            errors.render(|error: &ApiError, _request, status| {
                Some((status, error_body(error.code(), &error.to_string())))
            });
            errors.render(|_: &TooManyAttempts, request, status| {
                request
                    .path()
                    .starts_with("/api/")
                    .then(|| (status, error_body("rate_limited", RATE_LIMITED_TEXT)))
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
