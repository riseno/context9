use laravel::auth::social::Provider;
use laravel::config::ai::Ai;
use laravel::db::{AssertSqlSafe, DatabaseError, SqlSafeStr};
use laravel::foundation::ApplicationBuilder;
use laravel::head::Head;
use laravel::http::client::Client;
use laravel::inertia::props;
use laravel::prelude::*;
use laravel::rate_limit::TooManyAttempts;
use laravel::{Application, inertia, model};
use serde_json::json;

use crate::config::production::Production;
use crate::http::handlers::{ApiError, KEY_REQUIRED_TEXT, QUERY_TIMEOUT_TEXT, RATE_LIMITED_TEXT, error_body};
use crate::http::middleware::{
    HandleInertiaRequests, access_log, add_security_headers, example_middleware, inflight_gate, record_client_network,
    record_route,
};
use crate::models::User;
use crate::routes;
use crate::social::GitHub;

laravel::db::migrations!(fn migrations = "database/migrations");

/// Postgres' `query_canceled`.
const QUERY_CANCELED: &str = "57014";

/// Whether Postgres stopped the statement, as it does past the web server's statement timeout.
pub(crate) fn statement_cancelled(error: &DatabaseError) -> bool {
    error
        .as_server_error()
        .is_some_and(|server| server.code.as_deref() == Some(QUERY_CANCELED))
}

pub fn configure() -> ApplicationBuilder {
    let app = application();
    #[cfg(feature = "sentry")]
    let app = with_sentry(app);
    app
}

/// The application, but the optional error reporting.
fn application() -> ApplicationBuilder {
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
            // The web server's statement timeout: the query was too broad for now, not a fault.
            errors.render(|error: &DatabaseError, request, _status| {
                (statement_cancelled(error) && request.path().starts_with("/api/")).then(|| {
                    error_body("timeout", QUERY_TIMEOUT_TEXT)
                        .with_status(StatusCode::SERVICE_UNAVAILABLE)
                        .with_header("retry-after", "30")
                })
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
                web.prepend((record_route, inflight_gate))
                    .append(record_client_network)
                    .append(inertia::middleware(HandleInertiaRequests))
                    .append(example_middleware)
                    .append(add_security_headers);
            });

            middleware.api(|api| {
                api.prepend((record_route, inflight_gate)).append(record_client_network);
            });
        })
}

/// Error lines, and nothing else, sent to Sentry while `SENTRY_DSN` is set; without it nothing
/// starts. No event carries the request (its body, headers, cookies and query string) or any
/// personal data, and the guard in the container sends what is left as the process exits.
#[cfg(feature = "sentry")]
fn with_sentry(app: ApplicationBuilder) -> ApplicationBuilder {
    use laravel::config::Config;
    use sentry::integrations::tracing::ErrorLayer;
    use tracing_subscriber::Layer;
    use tracing_subscriber::filter::LevelFilter;

    use crate::config::services::Sentry;

    struct Reporting(#[expect(dead_code, reason = "held for its drop")] Option<sentry::ClientInitGuard>);

    fn dsn(config: &Config) -> Option<sentry::types::Dsn> {
        let dsn = config.section::<Sentry>().dsn.clone().filter(|dsn| !dsn.is_empty())?;
        dsn.parse()
            .inspect_err(|_| tracing::warn!("SENTRY_DSN is not a DSN: no error is sent to Sentry"))
            .ok()
    }

    app.with_logging(|logging, config| {
        if dsn(config).is_some() {
            logging.layer(ErrorLayer::new().with_filter(LevelFilter::ERROR));
        }
    })
    .with_services(|app| {
        app.singleton(|_| async {
            Ok(Reporting(dsn(&laravel::config()).map(|dsn| {
                let options = sentry::ClientOptions::new()
                    .maybe_release(sentry::release_name!())
                    .send_default_pii(false)
                    .before_send(|mut event| {
                        event.request = None;
                        Some(event)
                    });
                sentry::init((dsn, options))
            })))
        });
    })
    .booted(|app| async move { app.resolve::<Reporting>().await.map(drop) })
}

/// Has Postgres cancel any statement of this process past `DB_WEB_STATEMENT_TIMEOUT_MS`, so a
/// broad query cannot hold the database after its caller gave up. For the web server alone
/// (`production::serves_web`): migrations, backups and index runs take as long as they take.
pub fn bound_statements(app: ApplicationBuilder) -> ApplicationBuilder {
    app.with_config(|config, env| {
        let milliseconds: u64 = env.get("DB_WEB_STATEMENT_TIMEOUT_MS").unwrap_or(8000);
        let name = config.database.default.clone();
        if milliseconds > 0
            && let Some(connection) = config.database.connections.get_mut(&name)
        {
            connection
                .init_sql
                .push(AssertSqlSafe(format!("SET statement_timeout = {milliseconds}")).into_sql_str());
        }
    })
}

pub fn create() -> Application {
    configure().create()
}
