mod support;

use std::io::{BufRead, BufReader};
use std::net::{Ipv6Addr, TcpListener};
use std::sync::{Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use app::models::feedback::network_hash;
use app::models::{User, api_key};
use app::retrieval::shed::{self, EmbedPermit};
use laravel::config::Env;
use laravel::config::logging::LogFormat;
use laravel::foundation::ApplicationBuilder;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{fake_embeddings, seed_demo};

const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";

/// Every line Laravel Cloud's socket has received, in order.
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The address of a socket of the test's own, which keeps every line sent to it in [`LINES`].
fn socket() -> &'static str {
    static ADDRESS: OnceLock<String> = OnceLock::new();
    ADDRESS.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let address = format!("tcp://{}", listener.local_addr().expect("the socket's address"));
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                std::thread::spawn(move || {
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        LINES.lock().expect("the lines").push(line);
                    }
                });
            }
        });
        address
    })
}

/// Lines go to Laravel Cloud's channel at `info`, which writes JSON whatever `LOG_FORMAT` says.
/// The database cache, a slot for every answer and no reused query vector, as in production.
fn logged() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("LOG_CHANNEL", "laravel-cloud-socket"),
        ("LOG_FORMAT", "text"),
        ("LOG_LEVEL", "info"),
        ("LARAVEL_CLOUD_LOG_SOCKET", socket()),
        ("CACHE_STORE", "database"),
        ("CACHE_RESPONSE_MAX_ENTRIES", "1099511627776"),
        ("EMBEDDINGS_QUERY_CACHE_SECONDS", "0"),
        ("LIMIT_ANON_PER_MINUTE", "1000"),
    ])
}

fn logging() -> Application {
    logged().create()
}

/// With an API route of the test's own that panics.
fn with_a_panic() -> Application {
    logged()
        .with_routing(|routing, _| {
            routing.api(|route| {
                route.post("/v2/panics", || async {
                    panic!("the handler gave up");
                    #[expect(unreachable_code, reason = "the handler's response type")]
                    ""
                });
            });
        })
        .create()
}

/// Installs `app`'s logger, once for the whole test binary: a process has one, and every test
/// here configures it the same.
fn install(app: &Application) {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| std::mem::forget(app.init_logging().expect("the logger")));
}

/// Every line received so far, each parsed.
fn all_lines() -> Vec<Value> {
    LINES
        .lock()
        .expect("the lines")
        .iter()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|error| panic!("{error}: {line}")))
        .collect()
}

/// Every line received so far, as the socket received them.
fn all_text() -> String {
    LINES.lock().expect("the lines").join("\n")
}

/// The lines of the request `response` answered, once its access line has come.
fn lines_of(response: &TestResponse) -> Vec<Value> {
    let id = response.header("x-request-id").expect("a request id");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let lines: Vec<Value> = all_lines()
            .into_iter()
            .filter(|line| line["request"]["id"] == id)
            .collect();
        if lines.iter().any(|line| line["target"] == "access") {
            return lines;
        }
        assert!(Instant::now() < deadline, "no access line for {id}: {lines:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The request's one access line.
fn access(response: &TestResponse) -> Value {
    let mut lines: Vec<Value> = lines_of(response)
        .into_iter()
        .filter(|line| line["target"] == "access")
        .collect();
    assert_eq!(lines.len(), 1, "one access line: {lines:?}");
    lines.remove(0)
}

/// Both of the embedder's permits, as two embeddings in flight hold them.
async fn hold_permits() -> laravel::Result<Vec<EmbedPermit>> {
    let mut held = Vec::new();
    while let Some(permit) = shed::embed_permit().await? {
        held.push(permit);
    }
    Ok(held)
}

async fn key() -> laravel::Result<String> {
    let user = User::factory().create().await?;
    Ok(api_key::issue(&user, None).await?.0)
}

fn query_docs(query: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": "query-docs", "arguments": { "libraryId": "/acme/demo", "query": query } },
    })
}

#[laravel::test(app = logging)]
async fn an_access_line_has_route_status_duration_and_network(app: Application) -> laravel::Result<()> {
    install(&app);
    seed_demo().await?;

    let response = app.get("/libraries/acme/demo").with_ip([203, 0, 113, 9]).await;
    response.assert_ok();

    let line = access(&response);
    assert_eq!(line["level"], "info", "{line}");
    assert_eq!(line["request"]["method"], "GET", "{line}");
    assert_eq!(
        line["request"]["route"], "/libraries/{*slug}",
        "the template, not the path: {line}"
    );
    let fields = &line["fields"];
    assert_eq!(fields["status"], 200, "{line}");
    assert!(fields["duration_ms"].as_f64().is_some_and(|ms| ms >= 0.0), "{line}");
    assert_eq!(fields["key"], false, "{line}");
    assert_eq!(fields["cache"], "none", "{line}");
    assert_eq!(fields["degraded"], false, "{line}");
    assert_eq!(fields["client"], network_hash("203.0.113.9")[..16], "{line}");
    Ok(())
}

#[laravel::test(app = logging)]
async fn the_access_line_says_how_the_cache_and_the_embedder_answered(app: Application) -> laravel::Result<()> {
    install(&app);
    let _http = fake_embeddings();
    seed_demo().await?;
    let key = key().await?;

    let miss = app.get(CONTEXT).await;
    let hit = app.get(CONTEXT).token(&key).await;
    let _held = hold_permits().await?;
    let shed = app.post("/mcp").json(query_docs("routing handlers")).await;

    let seen: Vec<Value> = [&miss, &hit, &shed]
        .map(|response| {
            response.assert_ok();
            let line = access(response);
            json!([
                line["fields"]["cache"],
                line["fields"]["key"],
                line["fields"]["degraded"]
            ])
        })
        .into();
    assert_eq!(
        seen,
        [
            json!(["miss", false, false]),
            json!(["hit", true, false]),
            json!(["miss", false, true])
        ]
    );
    Ok(())
}

#[laravel::test(app = logging)]
async fn the_query_text_never_appears(app: Application) -> laravel::Result<()> {
    install(&app);
    let _http = fake_embeddings();
    seed_demo().await?;

    let asked = app
        .get("/api/v2/context?libraryId=/acme/demo&query=query-secret-words")
        .await;
    let posted = app.post("/mcp").json(query_docs("body-secret-words")).await;

    for response in [&asked, &posted] {
        response.assert_ok();
        assert_eq!(access(response)["fields"]["status"], 200);
    }
    let logged = all_text();
    for secret in ["query-secret-words", "body-secret-words", "query="] {
        assert!(!logged.contains(secret), "a line holds {secret:?}: {logged}");
    }
    Ok(())
}

#[laravel::test(app = logging)]
async fn the_authorization_header_never_appears(app: Application) -> laravel::Result<()> {
    install(&app);
    let _http = fake_embeddings();
    seed_demo().await?;
    let live = key().await?;
    let unknown = format!("ctx9sk-{}", laravel::str::random(43));
    let cookie = "context9_session=cookie-secret-value";

    let refused = app.get(CONTEXT).token(&unknown).header("cookie", cookie).await;
    refused.assert_unauthorized();
    let keyed = app.get(CONTEXT).token(&live).header("cookie", cookie).await;
    keyed.assert_ok();
    let page = app.get("/").header("cookie", cookie).await;
    page.assert_ok();

    assert_eq!(access(&refused)["fields"]["status"], 401);
    assert_eq!(access(&refused)["fields"]["key"], false);
    assert_eq!(access(&keyed)["fields"]["key"], true);
    assert_eq!(access(&page)["fields"]["status"], 200);
    let logged = all_text();
    for text in ["cookie-secret-value", "Bearer", "ctx9sk"] {
        assert!(!logged.contains(text), "a line holds {text:?}: {logged}");
    }
    for token in [&live, &unknown] {
        for window in 0..=token.len() - 8 {
            let part = &token[window..window + 8];
            assert!(!logged.contains(part), "a line holds {part:?} of a key: {logged}");
        }
    }
    Ok(())
}

#[laravel::test(app = logging)]
async fn the_full_ip_never_appears(app: Application) -> laravel::Result<()> {
    install(&app);
    let v4 = [
        app.get("/about").with_ip([203, 0, 113, 9]).await,
        app.get("/").with_ip([203, 0, 113, 9]).await,
    ];
    let v6 = [
        app.get("/about")
            .with_ip("2001:db8:4b1d:7::1".parse::<Ipv6Addr>().expect("an address"))
            .await,
        app.get("/")
            .with_ip("2001:db8:4b1d:ffff::2".parse::<Ipv6Addr>().expect("an address"))
            .await,
    ];

    let client = |response: &TestResponse| access(response)["fields"]["client"].clone();
    assert_eq!(client(&v4[0]), client(&v4[1]), "one network, one client");
    assert_eq!(client(&v6[0]), client(&v6[1]), "one /48, one client");
    assert_ne!(client(&v4[0]), client(&v6[0]));
    let logged = all_text();
    // Prefixes, so neither an address nor its /32 or /48 is in any form.
    for network in ["203.0.113.", "2001:db8:4b1d:"] {
        assert!(!logged.contains(network), "a line holds {network:?}: {logged}");
    }
    Ok(())
}

#[laravel::test(app = with_a_panic)]
async fn a_panic_is_logged_with_a_request_id_and_no_body(app: Application) -> laravel::Result<()> {
    install(&app);

    let response = app
        .post("/api/v2/panics")
        .json(json!({ "query": "panic-body-secret" }))
        .await;
    response.assert_status(500);

    let lines = lines_of(&response);
    let panic = lines
        .iter()
        .find(|line| line["target"] == "laravel::errors")
        .unwrap_or_else(|| panic!("the panic's line: {lines:?}"));
    assert_eq!(panic["level"], "error", "{panic}");
    assert!(
        panic["message"]
            .as_str()
            .is_some_and(|message| message.contains("the handler gave up")),
        "{panic}"
    );
    assert_eq!(access(&response)["fields"]["status"], 500);
    let logged = all_text();
    assert!(!logged.contains("panic-body-secret"), "a line holds the body: {logged}");
    Ok(())
}

#[laravel::test(app = logging)]
async fn json_lines_parse(app: Application) -> laravel::Result<()> {
    install(&app);

    let responses = [
        app.get("/").await,
        app.get("/no-such-page").await,
        app.get("/api/v2/no-such-route").await,
    ];

    for response in &responses {
        let id = response.header("x-request-id").expect("a request id");
        assert_eq!(access(response)["request"]["id"], id);
    }
    for line in all_lines() {
        assert!(line["level"].is_string() && line["message"].is_string(), "{line}");
        if line["target"] == "access" {
            assert!(
                line["request"]["id"].as_str().is_some_and(|id| !id.is_empty()),
                "{line}"
            );
        }
    }
    Ok(())
}

#[laravel::test]
async fn production_logs_json_lines_unless_told_otherwise() {
    let format = |envs: &[(&str, &str)]| {
        app::configure()
            .replace_env(Env::from_iter(envs.iter().copied()))
            .create()
            .config()
            .logging
            .format
    };

    assert_eq!(format(&[]), LogFormat::Json, "production is the default environment");
    assert_eq!(format(&[("APP_ENV", "production")]), LogFormat::Json);
    assert_eq!(
        format(&[("APP_ENV", "production"), ("LOG_FORMAT", "text")]),
        LogFormat::Text
    );
    assert_eq!(format(&[("APP_ENV", "local")]), LogFormat::Text);
}
