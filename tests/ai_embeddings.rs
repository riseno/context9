mod support;

use std::time::{Duration, Instant};

use app::ai::{self, Input};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{slow_embeddings, stuck_server};

fn batches_of_two() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_BATCH_SIZE", "2")
        .create()
}

fn odd_but_equal_url() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_URL", "http://LOCALHOST:80/v1/")
        .create()
}

fn stuck_embeddings() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_URL", format!("http://127.0.0.1:{}/v1", stuck_server()))
        .with_env("EMBEDDINGS_TIMEOUT_SECONDS", "60")
        .with_env("EMBEDDINGS_QUERY_TIMEOUT_SECONDS", "1")
        .create()
}

/// A server answering after 1.2 s, with a first query attempt of 300 ms and a retry of `retry_ms`.
fn slow_embeddings_retrying(retry_ms: &str) -> Application {
    app::testing::configure()
        .with_env(
            "EMBEDDINGS_URL",
            format!("http://127.0.0.1:{}/v1", slow_embeddings().port),
        )
        .with_env("EMBEDDINGS_QUERY_FIRST_TIMEOUT_MS", "300")
        .with_env("EMBEDDINGS_QUERY_RETRY_TIMEOUT_MS", retry_ms)
        .create()
}

fn slow_then_patient() -> Application {
    slow_embeddings_retrying("2500")
}

fn slow_then_impatient() -> Application {
    slow_embeddings_retrying("300")
}

fn query_server() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_QUERY_URL", "http://queries.test/v1")
        .create()
}

fn with_api_key() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_API_KEY", "secret")
        .create()
}

/// Answers each input with a vector whose components all equal the input's length, listed in
/// reverse so the client has to order them by `index`.
fn embeddings(dimensions: usize) -> impl Fn(&Request) -> Value + Send + Sync + 'static {
    move |request: &Request| {
        let inputs = request.data()["input"].as_array().cloned().unwrap_or_default();
        let mut data: Vec<Value> = inputs
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let length = text.as_str().unwrap_or_default().len() as f32;
                json!({ "object": "embedding", "index": index, "embedding": vec![length; dimensions] })
            })
            .collect();
        data.reverse();
        json!({ "object": "list", "model": "nomic-embed-text", "data": data })
    }
}

#[laravel::test]
async fn prefixes_documents_and_queries_differently(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));

    ai::embed(&["routing".to_owned()], Input::Document).await?;
    ai::embed(&["routing".to_owned()], Input::Query).await?;

    http.assert_sent(|request| request.data()["input"][0] == "search_document: routing");
    http.assert_sent(|request| request.data()["input"][0] == "search_query: routing");
    http.assert_sent(|request| request.data()["model"] == "nomic-embed-text");
    http.assert_sent(|request| request.url() == "http://127.0.0.1:11434/v1/embeddings");
    http.assert_not_sent(|request| request.data().get("dimensions").is_some());
    Ok(())
}

#[laravel::test(app = batches_of_two)]
async fn batches_by_batch_size_and_keeps_order(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));
    let texts: Vec<String> = (1..=5).map(|length| "x".repeat(length)).collect();

    let vectors = ai::embed(&texts, Input::Document).await?;

    let sizes: Vec<usize> = http
        .sent()
        .iter()
        .map(|request| request.data()["input"].as_array().map_or(0, Vec::len))
        .collect();
    assert_eq!(sizes, [2, 2, 1]);
    assert_eq!(vectors.len(), 5);
    let prefix = "search_document: ".len();
    for (i, vector) in vectors.iter().enumerate() {
        assert_eq!(vector.len(), 768);
        assert_eq!(vector[0], (prefix + i + 1) as f32);
    }
    Ok(())
}

#[laravel::test]
async fn rejects_wrong_dimension(_app: Application) {
    let _http = client::fake().with("*/embeddings", embeddings(4));

    let error = ai::embed(&["routing".to_owned()], Input::Query)
        .await
        .expect_err("4 dimensions");

    assert!(error.to_string().contains("768"), "{error}");
}

#[laravel::test]
async fn sends_no_bearer_token_without_a_key(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));

    ai::embed(&["routing".to_owned()], Input::Query).await?;

    http.assert_not_sent(|request| request.header("authorization").is_some());
    Ok(())
}

#[laravel::test(app = with_api_key)]
async fn sends_the_api_key_as_a_bearer_token(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));

    ai::embed(&["routing".to_owned()], Input::Query).await?;

    http.assert_sent(|request| request.has_header("authorization", "Bearer secret"));
    Ok(())
}

/// Item 207: on the one embeddings server a query waited behind an index run's batches, past the
/// request's 30 seconds. With `EMBEDDINGS_QUERY_URL` set, queries go there and documents do not.
#[laravel::test(app = query_server)]
async fn queries_have_a_server_of_their_own(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));

    ai::embed(&["routing".to_owned()], Input::Query).await?;
    ai::embed(&["routing".to_owned()], Input::Document).await?;

    let urls: Vec<String> = http.sent().iter().map(|request| request.url().to_string()).collect();
    assert_eq!(urls.len(), 2, "{urls:?}");
    assert!(urls[0].starts_with("http://queries.test/v1/"), "{urls:?}");
    assert!(!urls[1].contains("queries.test"), "{urls:?}");
    let lifted = format!(
        "{:?}",
        ai::lift_request_timeout(client::post("http://queries.test/v1/embeddings"))
    );
    assert!(
        lifted.contains("timeout: Some(0ns)"),
        "only EMBEDDINGS_QUERY_TIMEOUT_SECONDS bounds a query: {lifted}"
    );
    Ok(())
}

/// Needs the compose server and model: `scripts/pull-embedding-model.sh`, then
/// `cargo test --test ai_embeddings -- --ignored`.
#[laravel::test]
#[ignore]
async fn live_embedding_has_768_dimensions(_app: Application) -> laravel::Result<()> {
    let vectors = ai::embed(
        &["How do I define a route?".to_owned(), "Middleware".to_owned()],
        Input::Document,
    )
    .await?;

    assert_eq!(vectors.len(), 2);
    assert!(vectors.iter().all(|vector| vector.len() == 768));
    assert_ne!(vectors[0], vectors[1]);
    Ok(())
}

/// The HTTP client's default 30-second limit per request would end a slow CPU batch before the
/// embed call's own deadline (`EMBEDDINGS_TIMEOUT_SECONDS`), which the framework only sets as a
/// total timeout.
#[laravel::test]
fn model_requests_wait_for_the_calls_own_deadline(_app: Application) {
    let lifted = |url: &str| format!("{:?}", ai::lift_request_timeout(client::post(url)));
    assert!(
        lifted("http://127.0.0.1:11434/v1/embeddings").contains("timeout: Some(0ns)"),
        "{}",
        lifted("http://127.0.0.1:11434/v1/embeddings")
    );
    assert!(lifted("http://127.0.0.1:11434/v1/chat/completions").contains("timeout: Some(0ns)"));
    assert!(lifted("https://docs.example/llms.txt").contains("timeout: None"));
    assert!(lifted("http://127.0.0.1:11434/v1-other/embeddings").contains("timeout: None"));
}

#[laravel::test(app = odd_but_equal_url)]
fn the_lift_matches_the_configured_url_in_any_spelling(_app: Application) {
    let lifted = format!(
        "{:?}",
        ai::lift_request_timeout(client::post("http://localhost/v1/embeddings"))
    );
    assert!(lifted.contains("timeout: Some(0ns)"), "{lifted}");
}

#[laravel::test(app = stuck_embeddings)]
async fn a_query_embedding_gives_up_at_its_own_deadline(_app: Application) {
    let started = Instant::now();

    let error = ai::embed(&["routing".to_owned()], Input::Query)
        .await
        .expect_err("no answer");

    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}: {error}",
        started.elapsed()
    );
}

/// A query embedding gives up on a slow first attempt after a short timeout and asks once more.
#[laravel::test(app = slow_then_patient)]
async fn a_slow_first_query_embedding_is_retried_once(_app: Application) -> laravel::Result<()> {
    let started = Instant::now();

    let vectors = ai::embed(&["routing".to_owned()], Input::Query).await?;

    assert_eq!(vectors.len(), 1);
    assert!(
        started.elapsed() >= Duration::from_millis(1400),
        "the first attempt ends at 300 ms, the second answers 1.2 s later: {:?}",
        started.elapsed()
    );
    Ok(())
}

#[laravel::test(app = slow_then_impatient)]
async fn a_query_embedding_is_tried_twice_and_no_more(_app: Application) {
    let started = Instant::now();

    let _ = ai::embed(&["routing".to_owned()], Input::Query)
        .await
        .expect_err("both attempts time out");

    let elapsed = started.elapsed();
    assert!(
        (Duration::from_millis(550)..Duration::from_millis(1100)).contains(&elapsed),
        "{elapsed:?}"
    );
}
