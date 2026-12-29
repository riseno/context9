use laravel::cache;
use laravel::db;
use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::PRIVATE_NO_CACHE;
use crate::config::limits::Limits;
use crate::funding::{self, Ledger};
use crate::http::middleware::client_network::hashed_client_network;
use crate::models::api_key;

const POLICY: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/TAKEDOWN.md"));

/// 120 a minute per client network, as every other limit counts.
#[middleware]
pub async fn throttle_pages(request: Request, next: Next) -> laravel::Result<Response> {
    Throttle::per_minute(120)
        .bucket("pages")
        .by(format!("net:{}", hashed_client_network()))
        .handle(request, next)
        .await
}

#[derive(Serialize, Deserialize)]
struct Stats {
    libraries: u64,
    snippets: u64,
}

/// `/funding`'s public totals: nothing per user, network, library or query.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    libraries: u64,
    queries_per_day: u64,
    libraries_requested: u64,
}

/// An MCP client's install snippet, without a key and with one.
#[derive(Serialize)]
struct Client {
    name: &'static str,
    hint: &'static str,
    config: String,
    keyed: String,
}

/// `GET /`: what is served, a search, and how to connect each client. Every web response sets the
/// session and XSRF cookies, so only the visitor's own browser may keep it, and only to revalidate:
/// a kept copy would hide a notice flashed for this page and a login or logout since.
pub async fn home() -> laravel::Result<Page> {
    let stats = cache::remember("pages:stats", 5.minutes(), served).await?;
    let page = inertia::render("Home", props! { stats, clients => clients() });

    Ok(page.with_header("cache-control", PRIVATE_NO_CACHE))
}

/// `GET /about`, with the per-minute limits this server counts.
pub async fn about() -> Page {
    let limits = Limits::current();
    inertia::render(
        "About",
        props! { limits => json!({ "anonymous": limits.anon_per_minute, "keyed": limits.key_per_minute }) },
    )
}

/// `GET /funding`: `funding/ledger.json`, with its total, what is not yet covered and the usage.
pub async fn funding() -> laravel::Result<Page> {
    let ledger = Ledger::load()?;
    let total = ledger.total();
    let gap = funding::gap(total, ledger.received_monthly_usd);
    let usage = cache::remember("pages:usage", 1.hours(), usage).await?;
    Ok(inertia::render("Funding", props! { ledger, total, gap, usage }))
}

/// `GET /sponsors`: the tiers, those `funding/sponsors.json` lists, and what sponsorship buys.
pub async fn sponsors() -> laravel::Result<Page> {
    let sponsors = funding::sponsors()?;
    Ok(inertia::render(
        "Sponsors",
        props! { sponsors, tiers => funding::TIERS, rule => funding::NEUTRALITY_RULE },
    ))
}

/// `GET /takedown`: `resources/TAKEDOWN.md`, as built into the binary.
pub async fn takedown() -> Page {
    inertia::render("Takedown", props! { policy => POLICY })
}

/// The active libraries with a served version, and the snippets those versions serve: one read of
/// the versions' totals, not a count of the snippets table, which also holds staged generations.
async fn served() -> laravel::Result<Stats> {
    let rows = db::query!(
        "SELECT count(DISTINCT l.id) AS libraries, COALESCE(sum(v.total_snippets), 0)::bigint AS snippets
         FROM libraries l JOIN library_versions v ON v.library_id = l.id AND v.generation > 0
         WHERE l.state = 'active'"
    )
    .select()
    .await?;
    let count = |name: &str| -> laravel::Result<u64> {
        let value: i64 = rows.first().map(|row| row.try_get(name)).transpose()?.unwrap_or(0);
        Ok(u64::try_from(value).unwrap_or(0))
    };
    Ok(Stats {
        libraries: count("libraries")?,
        snippets: count("snippets")?,
    })
}

/// The libraries served now; the answered queries a day over the last 7 complete days, to the
/// nearest whole; and the library IDs a lookup added or a user submitted, each once.
async fn usage() -> laravel::Result<Usage> {
    let today = laravel::time::today();
    let week_ago = laravel::now().minus(7.days()).date();
    let week = db::query!(
        "SELECT COALESCE(sum(queries), 0)::bigint FROM query_stats WHERE day >= {week_ago} AND day < {today}"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0);
    let libraries_requested = db::query!(
        "SELECT count(*) FROM
             (SELECT slug FROM libraries WHERE origin = 'on_demand' UNION SELECT slug FROM submissions) requested"
    )
    .scalar::<u64>()
    .await?
    .unwrap_or(0);
    Ok(Usage {
        libraries: served().await?.libraries,
        queries_per_day: (u64::try_from(week).unwrap_or(0) + 3) / 7,
        libraries_requested,
    })
}

fn clients() -> Vec<Client> {
    let url = format!("{}/mcp", laravel::config().app.url.trim_end_matches('/'));
    let bearer = format!("Bearer {}…", api_key::PREFIX);
    let places = [
        ("Claude Code", "Run in a terminal."),
        ("Cursor", "Add to ~/.cursor/mcp.json."),
        ("VS Code", "Add to .vscode/mcp.json in your project."),
        ("Codex", "Add to ~/.codex/config.toml."),
        ("Gemini CLI", "Add to ~/.gemini/settings.json."),
    ];
    places
        .into_iter()
        .zip(configs(&url, None).into_iter().zip(configs(&url, Some(&bearer))))
        .map(|((name, hint), (config, keyed))| Client {
            name,
            hint,
            config,
            keyed,
        })
        .collect()
}

/// Each client's configuration for the server at `url`, sending `authorization` when given.
fn configs(url: &str, authorization: Option<&str>) -> [String; 5] {
    let server = |mut server: Value| {
        if let Some(value) = authorization {
            server["headers"] = json!({ "Authorization": value });
        }
        server
    };
    let pretty = |config: Value| serde_json::to_string_pretty(&config).unwrap_or_default();
    let mut claude = format!("claude mcp add --transport http context9 {url}");
    let mut codex = format!("[mcp_servers.context9]\nurl = \"{url}\"");
    if let Some(value) = authorization {
        claude.push_str(&format!(" --header \"Authorization: {value}\""));
        codex.push_str(&format!("\nhttp_headers = {{ Authorization = \"{value}\" }}"));
    }

    [
        claude,
        pretty(json!({ "mcpServers": { "context9": server(json!({ "url": url })) } })),
        pretty(json!({ "servers": { "context9": server(json!({ "type": "http", "url": url })) } })),
        codex,
        pretty(json!({ "mcpServers": { "context9": server(json!({ "httpUrl": url })) } })),
    ]
}
