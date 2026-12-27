mod support;

use std::io::{BufRead, BufReader};
use std::net::{Ipv6Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use app::ingest::host;
use app::models::feedback::network_hash;
use app::models::{Library, LibraryOrigin, LibraryVersion, User, VersionState, api_key};
use app::observability::alerts::{self, Alert};
use app::observability::ops;
use app::retrieval::shed::{self, EmbedPermit, Mode};
use laravel::config::Env;
use laravel::config::logging::LogFormat;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::task;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Dates;
use laravel::{cache, db};
use serde_json::{Value, json};
use support::{fake_embeddings, seed_demo, slow_embeddings, stuck_server};

const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";
const METRICS_TOKEN: &str = "metrics-token-of-the-tests";
const WEBHOOK: &str = "https://alerts.example/hooks/webhook-secret-path";
const OPERATOR: i64 = 4242;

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

/// A database that takes connections and never answers, and no test database to borrow.
fn database_down() -> Application {
    app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env(
            "DATABASE_URL",
            format!("postgres://context9:unused@127.0.0.1:{}/context9", stuck_server()),
        )
        .create()
}

/// An embeddings server that never answers, which queries would wait 20 seconds for.
fn stuck_embedder() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_URL", format!("http://127.0.0.1:{}/v1", stuck_server()))
        .with_env("EMBEDDINGS_QUERY_TIMEOUT_SECONDS", "20")
        .create()
}

/// An embeddings server that answers each request after 1.2 seconds.
fn slow_embedder() -> Application {
    app::testing::configure()
        .with_env(
            "EMBEDDINGS_URL",
            format!("http://127.0.0.1:{}/v1", slow_embeddings().port),
        )
        .create()
}

/// On-demand lookups on, with no GitHub token.
fn tokenless_ondemand() -> Application {
    app::testing::configure()
        .with_envs([("ONDEMAND_ENABLED", "true"), ("GITHUB_TOKEN", "")])
        .create()
}

/// A secret or a host in every setting `/ready` reads, each a word no body holds otherwise.
fn with_secrets() -> Application {
    app::testing::configure()
        .with_envs([
            ("EMBEDDINGS_URL", "https://embedder-secret-host.example/v1"),
            ("EMBEDDINGS_API_KEY", "sk-or-v1-embedder-secret-key"),
            ("ONDEMAND_ENABLED", "true"),
            ("GITHUB_TOKEN", "ghp_github-secret-token"),
        ])
        .create()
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

/// Installs the logger of [`logging`], once for the whole test binary: a process has one, so a
/// test may build its own application any way and still have its lines captured.
fn install() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| std::mem::forget(logging().init_logging().expect("the logger")));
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
    install();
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
    install();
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
    install();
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
    install();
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
    install();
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
    install();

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
    install();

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

#[laravel::test(app = logging)]
async fn a_failed_query_embedding_logs_none_of_the_providers_text(app: Application) -> laravel::Result<()> {
    install();
    seed_demo().await?;
    // A provider that quotes the input back in its error, as some do.
    let _echo = client::fake().with("*/embeddings", |request: &Request| {
        let message = format!("cannot embed {}", request.data()["input"]);
        client::response()
            .status(400)
            .json(json!({ "error": { "message": message } }))
    });

    let found = app
        .get("/api/v2/context?libraryId=/acme/demo&query=routing+echoed-query-words")
        .await;
    let unmatched = app
        .get("/api/v2/context?libraryId=/acme/demo&query=echoed-query-words")
        .await;

    found.assert_ok().assert_header("x-context9-degraded", "lexical");
    let lines = lines_of(&found);
    let warning = lines
        .iter()
        .find(|line| line["level"] == "warning")
        .unwrap_or_else(|| panic!("the embedding's warning: {lines:?}"));
    assert_eq!(
        warning["message"], "the query embedding failed; ranking by full text alone",
        "{warning}"
    );
    assert_eq!(warning["fields"]["status"], 400, "{warning}");
    // Full text found nothing, so the failure is the answer, and the framework reports it.
    unmatched.assert_status(500);
    let lines = lines_of(&unmatched);
    assert!(
        lines.iter().any(|line| line["target"] == "laravel::errors"),
        "{lines:?}"
    );
    let logged = all_text();
    assert!(
        !logged.contains("echoed-query-words"),
        "a line holds the query: {logged}"
    );
    Ok(())
}

#[laravel::test]
async fn ready_is_200_when_everything_works(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let response = app.get("/ready").await;

    response.assert_ok().assert_header("cache-control", "no-store");
    assert_eq!(
        response.json(),
        json!({
            "ready": true,
            "checks": {
                "database": "ok",
                "migrations": "ok",
                "queue": "ok",
                "embedder": "ok",
                "github_token": "off",
            },
            "degraded": [],
            "failing": [],
        })
    );
    Ok(())
}

#[laravel::test(app = database_down)]
async fn ready_is_503_when_the_database_is_down(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let started = Instant::now();
    let response = app.get("/ready").await;

    assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    response.assert_status(503).assert_header("cache-control", "no-store");
    assert_eq!(
        response.json(),
        json!({
            "ready": false,
            "checks": {
                "database": "failing",
                "migrations": "unknown",
                "queue": "unknown",
                "embedder": "ok",
                "github_token": "off",
            },
            "degraded": [],
            "failing": ["database"],
        })
    );
    let body = response.text();
    for host in ["127.0.0.1", &stuck_server().to_string(), "context9:unused"] {
        assert!(!body.contains(host), "the body holds {host:?}: {body}");
    }
    Ok(())
}

#[laravel::test]
async fn ready_is_503_while_a_migration_is_pending(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    db::query!("DELETE FROM migrations WHERE migration = (SELECT max(migration) FROM migrations)")
        .delete()
        .await?;

    let response = app.get("/ready").await;

    response.assert_status(503);
    assert_eq!(response.json()["failing"], json!(["migrations"]));
    assert_eq!(response.json()["checks"]["database"], "ok");
    Ok(())
}

#[laravel::test(app = stuck_embedder)]
async fn a_down_embedder_is_degraded_not_unready(app: Application) -> laravel::Result<()> {
    let started = Instant::now();
    let response = app.get("/ready").await;

    assert!(
        started.elapsed() < Duration::from_millis(3500),
        "the probe gives up after two seconds: {:?}",
        started.elapsed()
    );
    response.assert_ok();
    let body = response.json();
    assert_eq!(body["ready"], true, "{body}");
    assert_eq!(body["checks"]["embedder"], "degraded", "{body}");
    assert_eq!(body["degraded"], json!(["embedder"]), "{body}");
    assert_eq!(body["failing"], json!([]), "{body}");
    Ok(())
}

#[laravel::test(app = tokenless_ondemand)]
async fn on_demand_without_a_github_token_is_degraded(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let response = app.get("/ready").await;

    response.assert_ok();
    assert_eq!(response.json()["degraded"], json!(["github_token"]));
    Ok(())
}

#[laravel::test(app = with_secrets)]
async fn ready_body_has_no_secret_or_host(app: Application) -> laravel::Result<()> {
    let _refused = client::fake().with(
        "*/embeddings",
        client::response().status(401).json(json!({
            "error": { "message": "provider-secret-text: invalid key sk-or-v1-embedder-secret-key" }
        })),
    );
    let app_key = app.config().app.key.clone().unwrap_or_default();
    assert!(!app_key.is_empty());

    let response = app.get("/ready").await;

    response.assert_ok();
    assert_eq!(response.json()["degraded"], json!(["embedder"]));
    let body = response.text();
    for secret in [
        "embedder-secret-host",
        "sk-or-v1",
        "ghp_",
        "provider-secret-text",
        "127.0.0.1",
        "55470",
        "password",
        "postgres",
        &app_key,
    ] {
        assert!(!body.contains(secret), "the body holds {secret:?}: {body}");
    }
    Ok(())
}

#[laravel::test]
async fn ready_is_cheap(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    let queries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&queries);
    db::listen(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    app.freeze_time();

    let at_once = tokio::join!(
        app.get("/ready"),
        app.get("/ready"),
        app.get("/ready"),
        app.get("/ready"),
        app.get("/ready")
    );
    for response in <[TestResponse; 5]>::from(at_once) {
        response.assert_ok();
    }
    for _ in 0..15 {
        app.get("/ready").await.assert_ok();
    }

    let ran = queries.load(Ordering::SeqCst);
    assert_eq!(ran, 3, "queries for 20 hits within a second");
    assert_eq!(http.sent().len(), 1, "one embedding however often /ready is asked");

    app.travel(16.seconds());
    let _held = hold_permits().await?;
    let busy = app.get("/ready").await;

    busy.assert_ok();
    assert_eq!(busy.json()["degraded"], json!(["embedder"]));
    assert_eq!(http.sent().len(), 1, "no embedding while every permit is taken");
    assert!(queries.load(Ordering::SeqCst) <= 2 * 3);
    Ok(())
}

#[laravel::test]
async fn ready_answers_while_the_gate_is_full(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let mut held = Vec::new();
    while let Some(admitted) = shed::admit(true).await? {
        held.push(admitted);
    }

    app.get("/libraries").await.assert_status(503);
    app.get("/ready").await.assert_ok();
    Ok(())
}

/// A `/ready` its caller hangs up on, as a client closing the connection drops the handler.
async fn hung_up(app: &Application) {
    let call = task::timeout(200.milliseconds(), app.get("/ready")).await;
    assert!(call.is_err(), "the call should still be waiting on its check");
}

#[laravel::test(app = slow_embedder)]
async fn a_caller_that_hangs_up_starts_no_second_probe(app: Application) -> laravel::Result<()> {
    let before = slow_embeddings().requests();

    hung_up(&app).await;
    let next = app.get("/ready").await;

    next.assert_ok();
    assert_eq!(next.json()["checks"]["embedder"], "ok", "{}", next.text());
    assert_eq!(slow_embeddings().requests() - before, 1, "one embedding for both calls");
    Ok(())
}

#[laravel::test]
async fn a_caller_that_hangs_up_starts_no_second_database_check(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    // Another connection locks the queue's table, so the check waits on it for its full second.
    let (locked, on_lock) = tokio::sync::oneshot::channel();
    let holder = task::spawn(async move {
        db::default_connection()?
            .outside_transaction()
            .transaction(async |tx| {
                db::query!(tx, "LOCK TABLE jobs IN ACCESS EXCLUSIVE MODE")
                    .statement()
                    .await?;
                let _ = locked.send(());
                task::sleep(2.seconds()).await;
                Ok(())
            })
            .await
    });
    on_lock.await.expect("the table locked");
    let readiness_queries = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&readiness_queries);
    db::listen(move |query| {
        if query.sql.starts_with("SELECT") {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });

    hung_up(&app).await;
    let next = app.get("/ready").await;

    let answered = readiness_queries.load(Ordering::SeqCst);
    assert_eq!(
        answered, 2,
        "one check's database and migrations queries for both calls"
    );
    next.assert_status(503);
    assert_eq!(next.json()["failing"], json!(["queue"]), "{}", next.text());
    holder.await??;
    Ok(())
}

/// `/metrics` open to the bearer of `METRICS_TOKEN`, and a GitHub token for the API calls.
fn metered() -> Application {
    app::testing::configure()
        .with_envs([("METRICS_TOKEN", METRICS_TOKEN), ("GITHUB_TOKEN", "ghp_test-token")])
        .create()
}

fn unmetered() -> Application {
    app::testing::configure().with_env("METRICS_TOKEN", "").create()
}

/// Alerts posted to the test's webhook, `/metrics` open, and one operator.
fn alerting() -> Application {
    app::testing::configure()
        .with_envs([
            ("ALERT_WEBHOOK_URL", WEBHOOK),
            ("METRICS_TOKEN", METRICS_TOKEN),
            ("OPERATOR_GITHUB_IDS", "4242"),
        ])
        .create()
}

fn unalerted() -> Application {
    app::testing::configure().with_env("ALERT_WEBHOOK_URL", "").create()
}

async fn scrape(app: &Application) -> String {
    let response = app.get("/metrics").token(METRICS_TOKEN).await;
    response.assert_ok();
    response.text()
}

/// A job on `queue`, ready to run since `waited` ago, or held by a worker.
async fn job(queue: &str, waited: laravel::time::Span, reserved: bool) -> laravel::Result<()> {
    let at = laravel::now().minus(waited).timestamp();
    let reserved_at = reserved.then_some(at);
    let payload = "{}";
    db::query!(
        "INSERT INTO jobs (queue, payload, attempts, reserved_at, available_at, created_at)
         VALUES ({queue}, {payload}, 0, {reserved_at}, {at}, {at})"
    )
    .statement()
    .await?;
    Ok(())
}

/// A version of a new library, in `state`.
async fn version(origin: LibraryOrigin, label: &str, state: VersionState) -> laravel::Result<LibraryVersion> {
    let library = create!(Library::factory() { origin }).await?;
    create!(LibraryVersion::factory() {
        library: &library,
        label,
        state,
        error: "the clone failed",
    })
    .await
}

/// What the webhook was sent, in order.
fn posts(http: &HttpFake) -> Vec<Value> {
    http.sent()
        .iter()
        .filter(|request| request.url() == WEBHOOK)
        .map(Request::data)
        .collect()
}

#[laravel::test(app = metered)]
async fn metrics_need_the_token(app: Application) -> laravel::Result<()> {
    app.get("/metrics").await.assert_unauthorized();
    app.get("/metrics")
        .token("metrics-token-of-the-testz")
        .await
        .assert_unauthorized();
    app.get("/metrics")
        .token(METRICS_TOKEN)
        .await
        .assert_ok()
        .assert_header("content-type", "text/plain; version=0.0.4; charset=utf-8")
        .assert_header("cache-control", "no-store");
    Ok(())
}

#[laravel::test(app = unmetered)]
async fn metrics_are_off_without_a_token(app: Application) -> laravel::Result<()> {
    app.get("/metrics").await.assert_status(404);
    app.get("/metrics").token(METRICS_TOKEN).await.assert_status(404);
    Ok(())
}

#[laravel::test(app = metered)]
async fn metrics_expose_queue_depth_and_run_states(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    job("indexing", 10.minutes(), false).await?;
    job("indexing", 1.minutes(), false).await?;
    job("indexing", 20.minutes(), true).await?;
    job("ondemand", 0.minutes(), false).await?;
    version(LibraryOrigin::Operator, "latest", VersionState::Queued).await?;
    version(LibraryOrigin::Operator, "latest", VersionState::Indexing).await?;
    version(LibraryOrigin::Operator, "latest", VersionState::Error).await?;
    let resets_at = (laravel::now().timestamp().as_second() + 600).to_string();
    let _github = client::fake().with(
        "api.github.com/*",
        client::response()
            .header("x-ratelimit-resource", "core")
            .header("x-ratelimit-remaining", "4321")
            .header("x-ratelimit-reset", &resets_at)
            .json(json!({ "stargazers_count": 7 })),
    );
    host::github_api("https://api.github.com/repos/acme/demo").await?;

    let scraped = scrape(&app).await;

    for line in [
        "context9_db_up 1",
        "context9_queue_depth{queue=\"indexing\"} 2",
        "context9_queue_depth{queue=\"ondemand\"} 1",
        "context9_queue_depth{queue=\"default\"} 0",
        "context9_oldest_queued_seconds 600",
        "context9_runs{state=\"queued\"} 1",
        "context9_runs{state=\"indexing\"} 1",
        "context9_runs{state=\"error\"} 1",
        "context9_runs_failed_24h 1",
        "context9_runs_overdue 0",
        "context9_github_rate_remaining 4321",
        "context9_libraries 2",
        "context9_pending_reviews 0",
        "context9_trust_failures 0",
    ] {
        assert!(
            scraped.lines().any(|scraped| scraped == line),
            "no {line:?} in\n{scraped}"
        );
    }
    for name in [
        "context9_http_requests_total",
        "context9_cache_total{result=\"hit\"}",
        "context9_shed_total{mode=\"lexical\"}",
        "context9_embed_seconds_bucket{kind=\"query\",le=\"+Inf\"}",
        "context9_embed_seconds_count{kind=\"document\"}",
        "context9_embed_failures_total{kind=\"query\"}",
    ] {
        assert!(scraped.contains(name), "no {name} in\n{scraped}");
    }
    // The gauge is what the cap counts: the failed first run holds no place.
    assert_eq!(Library::counted().await?, 2);

    app.travel(601.seconds());
    assert_eq!(
        ops::snapshot().await?.github_remaining,
        None,
        "GitHub started the hour over"
    );
    Ok(())
}

#[laravel::test(app = metered)]
async fn metric_labels_never_contain_request_data(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let key = key().await?;

    app.get("/api/v2/context?libraryId=/a/b&query=zzz").token(&key).await;
    app.get("/libraries/acme/demo").await.assert_ok();
    app.get("/no-such-page-zzz").await.assert_status(404);

    let scraped = scrape(&app).await;
    assert!(
        scraped.contains("context9_http_requests_total{route=\"/api/v2/context\",class=\"keyed\","),
        "{scraped}"
    );
    assert!(
        scraped.contains("context9_http_requests_total{route=\"/libraries/{*slug}\",class=\"anonymous\","),
        "{scraped}"
    );
    assert!(
        scraped.contains("context9_http_requests_total{route=\"/{fallback}\",class=\"anonymous\",status=\"4xx\"}"),
        "the fallback's template for a page that is not there: {scraped}"
    );
    for request_data in ["zzz", "/a/b", "acme", "ctx9sk", &key[..16]] {
        assert!(
            !scraped.contains(request_data),
            "the scrape holds {request_data:?}:\n{scraped}"
        );
    }
    Ok(())
}

#[laravel::test(app = metered)]
async fn metrics_answer_while_the_gate_is_full(app: Application) -> laravel::Result<()> {
    let mut held = Vec::new();
    while let Some(admitted) = shed::admit(true).await? {
        held.push(admitted);
    }

    app.get("/libraries").await.assert_status(503);
    scrape(&app).await;
    Ok(())
}

#[laravel::test(app = alerting)]
async fn an_old_queued_run_raises_the_alert(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    job("indexing", 29.minutes(), false).await?;

    assert_eq!(alerts::evaluate(&ops::snapshot().await?), []);
    app.command("alerts:check").await.assert_successful();
    assert_eq!(posts(&http), Vec::<Value>::new());

    job("ondemand", 31.minutes(), false).await?;

    assert_eq!(alerts::evaluate(&ops::snapshot().await?), [Alert::QueuedRunOld]);
    app.command("alerts:check").await.assert_successful();
    assert_eq!(
        posts(&http),
        [json!({
            "alert": "queued_run_old",
            "text": "context9: a job has waited in a queue for over 30 minutes.",
            "content": "context9: a job has waited in a queue for over 30 minutes.",
        })]
    );
    Ok(())
}

#[laravel::test(app = alerting)]
async fn a_failed_run_raises_it_once_per_six_hours(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let failed = version(LibraryOrigin::Operator, "v2", VersionState::Error).await?;
    // An on-demand library's first run, which its next lookup tries again, raises nothing.
    version(LibraryOrigin::OnDemand, "latest", VersionState::Error).await?;

    app.command("alerts:check").await.assert_successful();
    app.command("alerts:check").await.assert_successful();

    let sent = posts(&http);
    assert_eq!(sent.len(), 1, "one post for two checks: {sent:?}");
    assert_eq!(sent[0]["alert"], "run_failed");
    let body = sent[0].to_string();
    let library = Library::find_or_fail(failed.library_id).await?;
    for named in [library.slug.as_str(), "alerts.example", "localhost", "the clone failed"] {
        assert!(!body.contains(named), "the post names {named:?}: {body}");
    }

    app.travel(361.minutes());
    app.command("alerts:check").await.assert_successful();
    assert_eq!(posts(&http).len(), 2, "posted again after six hours");
    Ok(())
}

#[laravel::test(app = unalerted)]
async fn no_webhook_url_sends_nothing(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    job("indexing", 2.hours(), false).await?;
    version(LibraryOrigin::Operator, "latest", VersionState::Error).await?;

    assert_eq!(
        alerts::evaluate(&ops::snapshot().await?),
        [Alert::QueuedRunOld, Alert::RunFailed]
    );
    app.command("alerts:check").await.assert_successful();
    assert!(!alerts::notify(Alert::RunFailed).await?);

    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = alerting)]
async fn queries_answered_by_full_text_for_ten_minutes_raise_the_alert(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let _held = hold_permits().await?;

    for minute in 0..=10 {
        let query = format!("{CONTEXT}+{minute}");
        app.get(&query)
            .await
            .assert_ok()
            .assert_header("x-context9-degraded", "lexical");
        let snapshot = ops::snapshot().await?;
        assert_eq!(snapshot.shed, Mode::Lexical, "minute {minute}");
        let raised = alerts::evaluate(&snapshot).contains(&Alert::QueriesLexical);
        assert_eq!(raised, minute == 10, "minute {minute}: {}", snapshot.shed_seconds);
        app.travel(61.seconds());
    }

    app.travel(3.minutes());
    let snapshot = ops::snapshot().await?;
    assert_eq!(snapshot.shed, Mode::Normal, "nothing was shed for three minutes");
    assert!(!alerts::evaluate(&snapshot).contains(&Alert::QueriesLexical));
    Ok(())
}

#[laravel::test(app = alerting)]
async fn the_status_page_matches_the_snapshot(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    job("indexing", 5.minutes(), false).await?;
    let failed = version(LibraryOrigin::Operator, "v1", VersionState::Error).await?;
    create!(LibraryVersion::factory() {
        library_id: failed.library_id,
        label: "v2",
        is_default: false,
        state: VersionState::Error,
        error: "the clone failed",
    })
    .await?;
    let operator = create!(User::factory() { github_id: OPERATOR }).await?;

    let page = app.get("/admin/status").acting_as(&operator).await;

    page.assert_ok();
    let snapshot = serde_json::to_value(ops::snapshot().await?)?;
    page.assert_inertia()
        .component("Admin/Status")
        .equals("snapshot", snapshot.clone());
    assert_eq!(snapshot["queueDepth"]["indexing"], 1, "{snapshot}");
    assert_eq!(snapshot["oldestQueuedSeconds"], 300, "{snapshot}");
    assert_eq!(snapshot["runs"]["error"], 2, "{snapshot}");
    let failed: Vec<Value> = snapshot["failedLast24h"]
        .as_array()
        .expect("the failed runs")
        .iter()
        .map(|run| json!([run["version"], run["reason"], run["retried"]]))
        .collect();
    assert_eq!(failed.len(), 2, "{snapshot}");
    assert!(failed.contains(&json!(["v1", "the clone failed", false])), "{snapshot}");
    assert!(failed.contains(&json!(["v2", "the clone failed", false])), "{snapshot}");
    Ok(())
}

#[laravel::test(app = metered)]
async fn alerts_yml_is_valid_yaml_and_names_only_exported_metrics(app: Application) -> laravel::Result<()> {
    #[derive(serde::Deserialize)]
    struct Rules {
        groups: Vec<Group>,
    }
    #[derive(serde::Deserialize)]
    struct Group {
        rules: Vec<Rule>,
    }
    #[derive(serde::Deserialize)]
    struct Rule {
        alert: String,
        expr: String,
    }
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/ops/alerts.yml");
    let rules: Rules = serde_yaml::from_str(&std::fs::read_to_string(path)?)?;
    let scraped = scrape(&app).await;

    let rules: Vec<Rule> = rules.groups.into_iter().flat_map(|group| group.rules).collect();
    assert_eq!(
        rules.len(),
        7,
        "{:?}",
        rules.iter().map(|rule| &rule.alert).collect::<Vec<_>>()
    );
    let metric = regex::Regex::new(r"\bcontext9_[a-z0-9_]+").expect("a pattern");
    for rule in &rules {
        let named: Vec<&str> = metric.find_iter(&rule.expr).map(|name| name.as_str()).collect();
        assert!(!named.is_empty(), "{} names no metric: {}", rule.alert, rule.expr);
        for name in named {
            assert!(
                scraped.contains(&format!("# TYPE {name} ")),
                "{} names {name}, which /metrics does not export",
                rule.alert
            );
        }
    }
    Ok(())
}

/// A workflow run in `status`, due `late` ago, with no worker's lease.
async fn workflow_run(status: &str, late: laravel::time::Span) -> laravel::Result<()> {
    let (id, wake_at) = (laravel::str::uuid().to_string(), laravel::now().minus(late).timestamp());
    let (workflow, data, connection, queue) = ("index-library-version", "{}", "database", "indexing");
    db::query!(
        "INSERT INTO workflow_runs (id, workflow, input, context, connection, queue, status, wake_at, created_at)
         VALUES ({id}, {workflow}, {data}, {data}, {connection}, {queue}, {status}, {wake_at}, {wake_at})"
    )
    .statement()
    .await?;
    Ok(())
}

#[laravel::test(app = alerting)]
async fn an_overdue_run_raises_the_alert(app: Application) -> laravel::Result<()> {
    workflow_run("waiting", 14.minutes()).await?;
    assert!(!alerts::evaluate(&ops::snapshot().await?).contains(&Alert::RunsOverdue));

    workflow_run("waiting", 16.minutes()).await?;

    assert!(scrape(&app).await.lines().any(|line| line == "context9_runs_overdue 1"));
    assert!(alerts::evaluate(&ops::snapshot().await?).contains(&Alert::RunsOverdue));
    // A running one that never took a lease is abandoned, as `workflow:recover` sees it.
    workflow_run("running", 0.minutes()).await?;
    assert_eq!(ops::snapshot().await?.overdue_runs, 2);
    Ok(())
}

#[laravel::test(app = alerting)]
async fn a_failed_operator_run_is_not_hidden_by_retried_ones(app: Application) -> laravel::Result<()> {
    version(LibraryOrigin::Operator, "latest", VersionState::Error).await?;
    for _ in 0..50 {
        version(LibraryOrigin::OnDemand, "latest", VersionState::Error).await?;
    }

    assert!(alerts::evaluate(&ops::snapshot().await?).contains(&Alert::RunFailed));
    assert!(
        scrape(&app)
            .await
            .lines()
            .any(|line| line == "context9_runs_failed_24h 1")
    );
    Ok(())
}

/// Alerts posted to a server that takes the connection and never answers.
fn stuck_webhook() -> Application {
    app::testing::configure()
        .with_env("ALERT_WEBHOOK_URL", format!("http://127.0.0.1:{}/hook", stuck_server()))
        .create()
}

#[laravel::test(app = stuck_webhook)]
async fn a_webhook_that_never_answers_is_given_up_after_5_seconds(_app: Application) -> laravel::Result<()> {
    let started = Instant::now();
    let posted = alerts::notify(Alert::RunFailed).await;

    let waited = started.elapsed();
    assert!(posted.is_err(), "{posted:?}");
    assert!(
        (Duration::from_millis(4500)..Duration::from_secs(6)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(
        cache::get::<bool>("alerts:run_failed").await?,
        None,
        "tried again at the next check"
    );
    Ok(())
}

#[laravel::test(app = metered)]
async fn metrics_time_each_phase_of_a_context_request(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    app.get(CONTEXT).await.assert_ok();

    let scraped = scrape(&app).await;

    assert!(
        scraped.contains("# TYPE context9_context_phase_seconds histogram"),
        "{scraped}"
    );
    for phase in ["cache", "embed", "sql", "rank"] {
        for series in [
            format!("context9_context_phase_seconds_bucket{{phase=\"{phase}\",le=\"0.01\"}} "),
            format!("context9_context_phase_seconds_bucket{{phase=\"{phase}\",le=\"10\"}} "),
            format!("context9_context_phase_seconds_sum{{phase=\"{phase}\"}} "),
        ] {
            assert!(scraped.contains(&series), "no {series} in\n{scraped}");
        }
        let none = format!("context9_context_phase_seconds_count{{phase=\"{phase}\"}} 0\n");
        assert!(!scraped.contains(&none), "{phase} was not observed:\n{scraped}");
    }
    Ok(())
}
