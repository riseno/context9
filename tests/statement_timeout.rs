//! The web server's statements are cancelled past `DB_WEB_STATEMENT_TIMEOUT_MS`; everything else's
//! run to the end.

mod support;

use std::time::{Duration, Instant};

use app::config::production;
use app::models::{Takedown, User};
use laravel::db;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::logs::Logs;
use support::{fake_embeddings, seed_demo};

/// The server as `main` builds it, its limit cut to a second.
fn web() -> Application {
    app::bound_statements(app::testing::configure().with_env("OPERATOR_GITHUB_IDS", "4242"))
        .with_env("DB_WEB_STATEMENT_TIMEOUT_MS", "1000")
        .create()
}

#[laravel::test(app = web)]
async fn a_slow_query_is_cancelled_and_answered_as_a_clean_error(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    // Every read of the libraries takes three seconds.
    db::query!("ALTER TABLE libraries RENAME TO libraries_kept")
        .statement()
        .await?;
    db::query!("CREATE VIEW libraries AS SELECT l.* FROM libraries_kept l, pg_sleep(3)")
        .statement()
        .await?;
    let logs = Logs::default();
    let _capture = tracing::subscriber::set_default(logs.clone());
    let started = Instant::now();

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=a-secret-question")
        .await;

    assert!(started.elapsed() < Duration::from_millis(2500), "not waited out");
    response.assert_status(503);
    assert!(response.header("retry-after").is_some());
    assert_eq!(response.json()["error"], "timeout");
    assert!(!logs.text().contains("a-secret-question"), "{}", logs.text());
    Ok(())
}

/// Every read of the snippets sleeps `first` seconds under the web's limit, and `retry` seconds
/// under the retry's.
async fn slow_snippets(first: f64, retry: f64) -> laravel::Result<()> {
    // A view's definition takes no bind parameters, so it reads them from a table.
    db::query!("CREATE TABLE naps AS SELECT {first}::float8 AS first, {retry}::float8 AS retry")
        .statement()
        .await?;
    db::query!("ALTER TABLE snippets RENAME TO snippets_kept")
        .statement()
        .await?;
    db::query!(
        "CREATE VIEW snippets AS SELECT s.* FROM snippets_kept s, naps n,
         pg_sleep(CASE current_setting('statement_timeout') WHEN '3s' THEN n.retry ELSE n.first END)"
    )
    .statement()
    .await?;
    Ok(())
}

fn query_docs(query: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
        "name": "query-docs", "arguments": { "libraryId": "/acme/demo", "query": query } } })
}

#[laravel::test(app = web)]
async fn a_cancelled_ranking_answers_from_full_text(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    slow_snippets(2.0, 0.0).await?;

    let response = app.get("/api/v2/context?libraryId=/acme/demo&query=routing").await;

    response.assert_ok();
    let body = response.text();
    assert!(
        body.contains("the library is busy; ranked by full text alone"),
        "{body}"
    );
    assert!(body.contains("Routing maps paths to handlers"), "{body}");
    assert!(response.header("etag").is_none(), "not to be kept");
    assert!(response.header("x-context9-degraded").is_none(), "no embedder shed");

    // The test's transaction outlives the retry's, so its `SET LOCAL` would too.
    db::query!("SET statement_timeout = 1000").statement().await?;

    let response = app
        .post("/mcp")
        .header("accept", "application/json, text/event-stream")
        .json(query_docs("routing handlers"))
        .await;

    response.assert_ok();
    let result = &response.json()["result"];
    assert_eq!(result["isError"], false, "{result}");
    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(text.contains("the library is busy"), "{text}");
    assert!(text.contains("Routing maps paths to handlers"), "{text}");
    Ok(())
}

#[laravel::test(app = web)]
async fn a_ranking_cancelled_twice_is_busy_never_a_server_error(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    slow_snippets(2.0, 5.0).await?;

    let response = app.get("/api/v2/context?libraryId=/acme/demo&query=routing").await;

    response.assert_status(503);
    assert_eq!(response.json()["error"], "timeout");

    let response = app
        .post("/mcp")
        .header("accept", "application/json, text/event-stream")
        .json(query_docs("routing handlers"))
        .await;

    response.assert_ok();
    let result = &response.json()["result"];
    assert_eq!(result["isError"], true, "{result}");
    assert_eq!(result["content"][0]["text"], "The library is busy; try again");
    Ok(())
}

/// Without a query vector, a full-text retry that finds nothing or is cancelled too says nothing
/// of the library: the caller is told to ask again, never given an error.
async fn assert_busy_without_a_vector(app: &Application, retry: f64, query: &str) -> laravel::Result<()> {
    let _down = client::fake().with("*/embeddings", 503);
    seed_demo().await?;
    slow_snippets(2.0, retry).await?;

    let response = app
        .post("/mcp")
        .header("accept", "application/json, text/event-stream")
        .json(query_docs(query))
        .await;

    response.assert_ok();
    let result = &response.json()["result"];
    assert_eq!(result["isError"], false, "{result}");
    response.assert_see("Try again shortly");
    Ok(())
}

#[laravel::test(app = web)]
async fn a_failed_embedding_and_an_empty_retry_are_busy(app: Application) -> laravel::Result<()> {
    assert_busy_without_a_vector(&app, 0.0, "zebra").await
}

#[laravel::test(app = web)]
async fn a_failed_embedding_and_a_ranking_cancelled_twice_are_busy(app: Application) -> laravel::Result<()> {
    assert_busy_without_a_vector(&app, 5.0, "routing").await
}

/// A takedown deletes a whole library's snippets, which may take longer than a query may.
#[laravel::test(app = web)]
async fn a_takedown_is_not_cut_short(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    db::query!(
        "CREATE FUNCTION slow_delete() RETURNS trigger LANGUAGE plpgsql
         AS 'BEGIN PERFORM pg_sleep(2); RETURN NULL; END'"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TRIGGER slow_delete BEFORE DELETE ON documents FOR EACH STATEMENT EXECUTE FUNCTION slow_delete()"
    )
    .statement()
    .await?;
    let operator = create!(User::factory() { github_id: 4242 }).await?;

    app.post("/admin/takedowns")
        .acting_as(&operator)
        .json(json!({ "libraryId": "/acme/demo", "reason": "asked", "requestedBy": "owner" }))
        .await
        .assert_successful();
    assert!(Takedown::covers("/acme/demo", "").await?);
    Ok(())
}

#[test]
fn only_the_web_server_is_bounded() {
    for serving in [&[][..], &["serve"], &["serve", "--port=80"]] {
        assert!(production::serves_web(serving), "{serving:?}");
    }
    for other in ["migrate", "queue:work", "schedule:work", "backup:run", "tinker"] {
        assert!(!production::serves_web(&[other]), "{other}");
    }
}
