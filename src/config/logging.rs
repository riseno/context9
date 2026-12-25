use laravel::config::app::Environment;
use laravel::config::logging::{LogFormat, Logging};
use laravel::config::{self, Env};

/// JSON lines in production, for a log collector, unless `LOG_FORMAT` says otherwise; text
/// elsewhere. Laravel Cloud's `laravel-cloud-socket` channel writes JSON whatever this says.
#[config::section]
fn logging(env: &Env) -> Logging {
    let production = env.get::<Environment>("APP_ENV").unwrap_or_default().is_production();
    let default = if production { LogFormat::Json } else { LogFormat::Text };
    Logging {
        format: env.get("LOG_FORMAT").unwrap_or(default),
        ..Logging::from_env(env)
    }
}
