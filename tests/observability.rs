mod support;

use std::io::{BufRead, BufReader};
use std::net::{Ipv6Addr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::{Duration, Instant};

use app::models::feedback::network_hash;
use app::models::{User, api_key};
use app::retrieval::shed::{self, EmbedPermit};
use laravel::config::Env;
use laravel::config::logging::LogFormat;
use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, Request};
use laravel::task;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{fake_embeddings, seed_demo, slow_embeddings, stuck_server};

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
