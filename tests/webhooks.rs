mod support;

use app::http::handlers::webhooks;
use app::ingest::register;
use app::models::LibraryKind;
use app::workflows::IndexLibraryVersion;
use hmac::{Hmac, KeyInit, Mac};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::workflow;
use serde_json::{Value, json};
use sha2::Sha256;
use support::fake_embeddings;
use support::git::Repo;

const SECRET: &str = "webhook-secret";

fn hooked() -> Application {
    app::testing::configure()
        .with_env("INGEST_WEBHOOK_SECRET", SECRET)
        .create()
}

fn hooked_database_queue() -> Application {
    app::testing::configure()
        .with_env("INGEST_WEBHOOK_SECRET", SECRET)
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

fn sign(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn deliver(app: &Application, event: &str, body: &[u8], signature: Option<&str>) -> TestResponse {
    let request = app
        .post("/api/v2/webhooks/github")
        .header("x-github-event", event)
        .header("content-type", "application/json")
        .body(body.to_vec());
    match signature {
        Some(signature) => request.header("x-hub-signature-256", signature).await,
        None => request.await,
    }
}

async fn signed(app: &Application, event: &str, body: &Value) -> TestResponse {
    let body = body.to_string().into_bytes();
    deliver(app, event, &body, Some(&sign(&body))).await
}

fn push(after: &str) -> Value {
    json!({
        "ref": "refs/heads/main",
        "after": after,
        "repository": { "html_url": "https://github.com/acme/demo" },
    })
}

fn repo() -> Repo {
    Repo::new(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide explains how routes reach their handlers.\n",
    )])
}

async fn indexed(app: &Application, repo: &Repo) -> laravel::Result<u64> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    Ok(registered.version.id)
}

#[laravel::test]
async fn disabled_without_a_secret_is_404(app: Application) {
    let body = push("0").to_string().into_bytes();
    let response = deliver(&app, "push", &body, Some(&sign(&body))).await;
    response.assert_status(404);
}

#[laravel::test(app = hooked)]
async fn bad_signature_is_401_and_parses_nothing(app: Application) {
    let workflows = workflow::fake();
    let body = push("0").to_string().into_bytes();
    let response = deliver(&app, "push", &body, Some(&sign(b"something else"))).await;
    response.assert_status(401);
    assert_eq!(response.json()["error"], "unauthorized");
    workflows.assert_nothing_started();

    // The framework checks a JSON-typed body's syntax before any route code runs; a body sent
    // as anything else reaches the signature check unparsed.
    let garbage = app
        .post("/api/v2/webhooks/github")
        .header("x-github-event", "push")
        .header("content-type", "application/octet-stream")
        .header("x-hub-signature-256", sign(b"something else"))
        .body(b"{not json".to_vec())
        .await;
    garbage.assert_status(401);
}

#[laravel::test(app = hooked)]
async fn missing_signature_header_is_401(app: Application) {
    let body = push("0").to_string().into_bytes();
    deliver(&app, "push", &body, None).await.assert_status(401);
    deliver(&app, "push", &body, Some("sha1=abc")).await.assert_status(401);
}

#[laravel::test(app = hooked)]
async fn valid_push_checks_the_library(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let version_id = indexed(&app, &repo).await?;
    let workflows = workflow::fake();

    let claimed = signed(&app, "push", &push("1111111111111111111111111111111111111111")).await;
    claimed.assert_status(202);
    assert_eq!(claimed.json(), json!({ "checked": 1, "started": 0, "failed": 0 }));
    workflows.assert_nothing_started();

    let head = repo.advance(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide now explains how middleware wraps handlers.\n",
    )]);
    let moved = signed(&app, "push", &push("2222222222222222222222222222222222222222")).await;

    assert_eq!(
        moved.json(),
        json!({ "checked": 1, "started": 1, "failed": 0 }),
        "{head}"
    );
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == version_id);
    Ok(())
}

#[laravel::test(app = hooked)]
async fn valid_push_for_an_unknown_repo_creates_nothing(app: Application) {
    let workflows = workflow::fake();
    let response = signed(&app, "push", &push("0")).await;
    response.assert_status(202);
    assert_eq!(response.json(), json!({ "checked": 0, "started": 0, "failed": 0 }));
    app.assert_database_empty("libraries").await;
    workflows.assert_nothing_started();
}

#[laravel::test(app = hooked)]
async fn ping_is_ok(app: Application) {
    let response = signed(&app, "ping", &json!({ "zen": "Keep it logically awesome." })).await;
    response.assert_ok();
    assert_eq!(response.json(), json!({ "ok": true }));
}

#[laravel::test(app = hooked)]
async fn other_events_are_ignored(app: Application) {
    let workflows = workflow::fake();
    let response = signed(&app, "issues", &push("0")).await;
    response.assert_status(202);
    assert_eq!(response.json(), json!({ "ignored": true }));
    workflows.assert_nothing_started();
}

#[laravel::test(app = hooked)]
async fn oversized_body_is_413_before_hashing(app: Application) {
    let body = vec![b' '; webhooks::MAX_BODY_BYTES + 1];
    let response = deliver(&app, "push", &body, Some(&sign(&body))).await;
    response.assert_status(413);
    let body = vec![b' '; webhooks::MAX_BODY_BYTES];
    let response = deliver(&app, "push", &body, Some(&sign(&body))).await;
    assert_ne!(response.status(), 413);
}

#[laravel::test(app = hooked_database_queue)]
async fn replayed_delivery_is_idempotent(app: Application) -> laravel::Result<()> {
    let repo = repo();
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    let mut version = registered.version;
    laravel::model::update!(version {
        generation: 1,
        state: app::models::VersionState::Finalized,
        commit_sha: "0000000000000000000000000000000000000000",
    })
    .await?;
    let body = push(&repo.head());

    for _ in 0..2 {
        signed(&app, "push", &body).await.assert_status(202);
    }

    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test]
fn signature_compare_is_constant_time_api(_app: Application) {
    let body = b"{}";
    assert!(webhooks::verify(SECRET, body, Some(&sign(body))));
    assert!(!webhooks::verify(SECRET, body, Some("sha256=abcd")), "short");
    assert!(!webhooks::verify(SECRET, body, Some("sha256=zz")), "not hex");
    assert!(!webhooks::verify(SECRET, body, Some(&sign(b"{ }"))));
    assert!(!webhooks::verify(SECRET, body, None));
    assert!(!webhooks::verify(
        SECRET,
        body,
        Some(&sign(body).replace("sha256=", "sha1="))
    ));
}

#[laravel::test(app = hooked)]
fn the_config_never_prints_the_secret(_app: Application) {
    let printed = format!("{:?}", app::config::ingest::Ingest::current());
    assert!(printed.contains("webhook_secret"), "{printed}");
    assert!(!printed.contains(SECRET), "{printed}");
}
