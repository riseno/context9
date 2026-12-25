use std::fmt;
use std::net::IpAddr;

use laravel::config::database::Source;
use laravel::config::session::Driver;
use laravel::config::social::Social;
use laravel::config::{Config, Section};
use laravel::cookie::SameSite;

use super::backup::Backup;
use super::embeddings::Embeddings;
use super::ingest::Ingest;
use super::ondemand::OnDemand;

/// What a hosted server needs beyond a local one.
#[derive(Clone, Section)]
pub struct Production {
    /// The proxies whose `X-Forwarded-For` is believed, as addresses or CIDRs; empty trusts none,
    /// except on Laravel Cloud, where it trusts the proxy that calls the server.
    #[env("TRUSTED_PROXIES", separator = ",")]
    pub trusted_proxies: Vec<String>,
    /// The GitHub ids of the operators.
    #[env("OPERATOR_GITHUB_IDS", separator = ",")]
    pub operator_github_ids: Vec<String>,
    /// The bearer token for the metrics endpoint; empty turns it off.
    #[env("METRICS_TOKEN", default = "")]
    pub metrics_token: String,
    /// Where operator alerts are posted; empty turns them off.
    #[env("ALERT_WEBHOOK_URL", default = "")]
    pub alert_webhook_url: String,
    /// The jobs a queue may hold before `alerts:check` says so.
    #[env("ALERT_QUEUE_DEPTH", default = 50)]
    pub alert_queue_depth: u64,
}

/// Every field but the metrics token and the webhook URL, whose path is often its secret.
impl fmt::Debug for Production {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Production")
            .field("trusted_proxies", &self.trusted_proxies)
            .field("operator_github_ids", &self.operator_github_ids)
            .field("metrics_token", &"[redacted]")
            .field("alert_webhook_url", &"[redacted]")
            .field("alert_queue_depth", &self.alert_queue_depth)
            .finish()
    }
}

/// What makes the environment unsafe to host, one line each naming its variable; empty when
/// nothing does. Never includes a secret's value.
pub fn problems(config: &Config) -> Vec<String> {
    let app = &config.app;
    let on_demand = config.section::<OnDemand>();
    let proxies = &config.section::<Production>().trusted_proxies;
    let admin_token = &config.section::<Ingest>().admin_token;
    let metrics_token = &config.section::<Production>().metrics_token;
    let embeddings = config.section::<Embeddings>();
    let mut problems = Vec::new();

    if app.key.as_deref().is_none_or(str::is_empty) {
        problems.push("`APP_KEY` is empty: generate one with `context9-server key:generate --show`.".to_owned());
    }
    if app.debug {
        problems.push(
            "`APP_DEBUG` is true: an error page would show anyone the error, the route and the request.".to_owned(),
        );
    }
    if database_password(config) == Some("password") {
        problems.push(
            "`DATABASE_URL` has the example's password `password`: give the database a generated one.".to_owned(),
        );
    }
    if on_demand.enabled && on_demand.github_token.is_empty() {
        problems.push(
            "`GITHUB_TOKEN` is empty while `ONDEMAND_ENABLED` is true: the GitHub API allows 5,000 requests an hour \
             with a token, 60 without, and past them on-demand lookups answer busy; set a token with no scopes."
                .to_owned(),
        );
    }
    if !admin_token.is_empty() && admin_token.chars().count() < 32 {
        problems.push(
            "`INGEST_ADMIN_TOKEN` is shorter than 32 characters: set a random one of 32 or more, or leave it empty \
             to turn the admin routes off."
                .to_owned(),
        );
    }
    if !metrics_token.is_empty() && metrics_token.chars().count() < 32 {
        problems.push(
            "`METRICS_TOKEN` is shorter than 32 characters: set a random one of 32 or more, or leave it empty to \
             turn `/metrics` off."
                .to_owned(),
        );
    }
    let backup = config.section::<Backup>();
    if backup.enabled() {
        for (variable, value) in [
            ("BACKUP_S3_BUCKET", &backup.bucket),
            ("BACKUP_S3_ACCESS_KEY_ID", &backup.access_key_id),
            ("BACKUP_S3_SECRET_ACCESS_KEY", &backup.secret_access_key),
            ("BACKUP_GPG_PUBLIC_KEY", &backup.gpg_public_key),
        ] {
            if value.is_empty() {
                problems.push(format!(
                    "`{variable}` is empty while `BACKUP_S3_ENDPOINT` is set: every `backup:run` would fail; set it, or \
                     unset the endpoint to turn the off-platform copy off."
                ));
            }
        }
    }
    if on_demand.enabled && proxies.is_empty() && !app.laravel_cloud {
        problems.push(
            "`TRUSTED_PROXIES` is empty while `ONDEMAND_ENABLED` is true: every caller would arrive with Caddy's \
             address and share one on-demand quota; set Caddy's network, such as `172.30.0.0/24`."
                .to_owned(),
        );
    }
    let malformed: Vec<String> = proxies
        .iter()
        .filter(|proxy| !is_address_or_network(proxy))
        .map(|proxy| format!("`{proxy}`"))
        .collect();
    if !malformed.is_empty() {
        problems.push(format!(
            "`TRUSTED_PROXIES` holds {}, not an address or CIDR: list Caddy's network, such as `172.30.0.0/24`; \
             `*` would let a caller that reaches the server without Caddy choose its own address; on Laravel Cloud, \
             leave it empty.",
            malformed.join(", ")
        ));
    }
    if config.session.secure == Some(false) {
        problems.push(
            "`SESSION_SECURE_COOKIE` is false: browsers would send the session cookie over plain HTTP.".to_owned(),
        );
    }
    if !config.session.http_only {
        problems.push(
            "`SESSION_HTTP_ONLY` is false: a script injected into a page could read the session cookie and take \
             over the session."
                .to_owned(),
        );
    }
    if config.session.same_site == SameSite::None {
        problems.push(
            "`SESSION_SAME_SITE` is none: browsers would send the session cookie with requests other sites start; \
             set it to lax."
                .to_owned(),
        );
    }
    if config.session.driver != Driver::Cookie && !config.session.encrypt {
        problems.push(
            "`SESSION_ENCRYPT` is false while `SESSION_DRIVER` keeps sessions on the server: a new API key waits \
             in the session for one redirect, and would be stored there as plain text; set it to true."
                .to_owned(),
        );
    }
    if embeddings.api_key.is_empty()
        && [&embeddings.url, &embeddings.query_url]
            .iter()
            .any(|url| url.starts_with("https://"))
    {
        problems.push(
            "`EMBEDDINGS_API_KEY` is empty while an `https://` embeddings server is set: a hosted provider refuses \
             every embedding without one, so queries answer from full text and indexing stops; set the key."
                .to_owned(),
        );
    }
    if embeddings.request_dimensions != 0
        && usize::try_from(embeddings.request_dimensions).ok() != Some(embeddings.dimensions)
    {
        problems.push(format!(
            "`EMBEDDINGS_REQUEST_DIMENSIONS` is {} but `EMBEDDINGS_DIMENSIONS` is {}: every vector the server \
             returns would be refused; set them to the same length.",
            embeddings.request_dimensions, embeddings.dimensions
        ));
    }
    for (variable, prefix) in [
        ("EMBEDDINGS_DOCUMENT_PREFIX", &embeddings.document_prefix),
        ("EMBEDDINGS_QUERY_PREFIX", &embeddings.query_prefix),
    ] {
        if !prefix.is_empty() && !prefix.ends_with(char::is_whitespace) {
            problems.push(format!(
                "`{variable}` does not end in a space or a newline: the text would run into it, and an editor that \
                 trims the value would change every vector; end it with a space."
            ));
        }
    }
    if !app.url.starts_with("https://") {
        problems.push(
            "`APP_URL` does not start with `https://`: links would be plain HTTP and the session cookie would not \
             be HTTPS-only."
                .to_owned(),
        );
    }
    problems
}

/// The problems that stop this process from starting: the server, the queue worker or the
/// scheduler in production. Every other command, `config:check` and `migrate` among them, runs.
pub fn refusal(config: &Config, arguments: &[impl AsRef<str>]) -> Vec<String> {
    let keeps_running = command(arguments)
        .is_none_or(|command| matches!(command, "serve" | "queue:work" | "schedule:work" | "schedule:run"));
    if config.app.env.is_production() && keeps_running {
        problems(config)
    } else {
        Vec::new()
    }
}

/// The default connection's URL, when it is configured as one.
pub fn database_url(config: &Config) -> Option<&str> {
    let database = &config.database;
    let Source::Url(url) = &database.connections.get(&database.default)?.source else {
        return None;
    };
    Some(url)
}

fn database_password(config: &Config) -> Option<&str> {
    let url = database_url(config)?;
    let authority = url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let (credentials, _) = authority.rsplit_once('@')?;
    Some(credentials.split_once(':')?.1)
}

/// What `try_trust_proxies` accepts, but `*`.
fn is_address_or_network(proxy: &str) -> bool {
    let Some((address, bits)) = proxy.split_once('/') else {
        return proxy.parse::<IpAddr>().is_ok();
    };
    match (address.parse::<IpAddr>(), bits.parse::<u8>()) {
        (Ok(IpAddr::V4(_)), Ok(bits)) => bits <= 32,
        (Ok(IpAddr::V6(_)), Ok(bits)) => bits <= 128,
        _ => false,
    }
}

/// Whether the arguments run the web server, the one process with a statement timeout.
pub fn serves_web(arguments: &[impl AsRef<str>]) -> bool {
    command(arguments).is_none_or(|command| command == "serve")
}

fn command(arguments: &[impl AsRef<str>]) -> Option<&str> {
    arguments
        .iter()
        .map(AsRef::as_ref)
        .find(|argument| !argument.starts_with('-'))
}

/// What a hosted server still lacks without being unsafe: `config:check` lists it, and no process
/// refuses to start over it, as the GitHub OAuth app is made once the server has a domain.
pub fn unfinished(config: &Config) -> Vec<String> {
    match config.section::<Social>().client("github") {
        Some(github) if !github.client_id.trim().is_empty() && !github.client_secret.trim().is_empty() => Vec::new(),
        _ => vec![
            "`GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET` are not both set: nobody can sign in, so there are no API \
             keys, submissions or operator pages; set both from the GitHub OAuth app."
                .to_owned(),
        ],
    }
}
