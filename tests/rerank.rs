mod support;

use std::time::{Duration, Instant};

use app::retrieval::rerank;
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::rerank::{entry, five, titles};
use support::stuck_server;

fn on(envs: &[(&str, &str)]) -> Application {
    envs.iter()
        .fold(
            app::testing::configure()
                .with_env("RERANK_ENABLED", "true")
                .with_env("RERANK_URL", "http://rerank.test")
                .with_env("RERANK_TOP_N", "3")
                // The in-flight count is the process's, shared by these tests as they run at once;
                // shedding is tested alone, in tests/rerank_shed.rs.
                .with_env("RERANK_MAX_IN_FLIGHT", "100"),
            |app, (key, value)| app.with_env(*key, *value),
        )
        .create()
}

fn enabled() -> Application {
    on(&[])
}

/// The reranker is a local server that never answers, within a 300 ms budget.
fn stuck() -> Application {
    let url = format!("http://127.0.0.1:{}", stuck_server());
    on(&[("RERANK_URL", &url), ("RERANK_TIMEOUT_MS", "300")])
}

#[laravel::test(app = enabled)]
async fn scores_reorder_the_top_n(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "rerank.test/rerank",
        json!([{ "index": 2, "score": 0.9 }, { "index": 0, "score": 0.5 }, { "index": 1, "score": 0.1 }]),
    );

    let reranked = rerank::rerank("signing", five()).await;

    assert_eq!(titles(&reranked), ["c", "a", "b", "d", "e"]);
    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].data()["query"], "signing");
    assert_eq!(sent[0].data()["truncate"], true);
    assert_eq!(sent[0].data()["texts"].as_array().map(Vec::len), Some(3));
    Ok(())
}

#[laravel::test]
async fn disabled_never_calls(_app: Application) -> laravel::Result<()> {
    let http = client::fake();

    assert_eq!(
        titles(&rerank::rerank("signing", five()).await),
        ["a", "b", "c", "d", "e"]
    );
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = stuck)]
async fn timeout_serves_the_input_order(_app: Application) -> laravel::Result<()> {
    let started = Instant::now();

    let reranked = rerank::rerank("signing", five()).await;

    assert_eq!(titles(&reranked), ["a", "b", "c", "d", "e"]);
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "{:?}",
        started.elapsed()
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn garbage_answers_serve_the_input_order(_app: Application) -> laravel::Result<()> {
    let scored = |pairs: &[(Value, Value)]| -> Value {
        pairs
            .iter()
            .map(|(index, score)| json!({ "index": index, "score": score }))
            .collect()
    };
    for (name, answer) in [
        (
            "wrong count",
            client::response().json(scored(&[(json!(0), json!(0.9)), (json!(1), json!(0.5))])),
        ),
        (
            "index 99",
            client::response().json(scored(&[
                (json!(99), json!(0.9)),
                (json!(0), json!(0.5)),
                (json!(1), json!(0.1)),
            ])),
        ),
        (
            "duplicate index",
            client::response().json(scored(&[
                (json!(1), json!(0.9)),
                (json!(1), json!(0.5)),
                (json!(0), json!(0.1)),
            ])),
        ),
        (
            "NaN as null",
            client::response().json(scored(&[
                (json!(2), json!(null)),
                (json!(0), json!(0.5)),
                (json!(1), json!(0.1)),
            ])),
        ),
        ("a 500", client::response().status(500).json(json!({ "error": "busy" }))),
        ("not JSON", client::response().body("<html>oops</html>")),
    ] {
        let _http = client::fake().with("rerank.test/rerank", answer);

        assert_eq!(
            titles(&rerank::rerank("signing", five()).await),
            ["a", "b", "c", "d", "e"],
            "{name}"
        );
    }
    Ok(())
}

#[laravel::test(app = enabled)]
async fn texts_are_bounded(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("rerank.test/rerank", |request: &Request| {
        let count = request.data()["texts"].as_array().map_or(0, Vec::len);
        (0..count)
            .map(|index| json!({ "index": index, "score": 1.0 / (index as f64 + 1.0) }))
            .collect::<Value>()
    });
    let mut ranked = five();
    ranked[0] = entry("huge", &"x".repeat(10 * 1024 * 1024));

    rerank::rerank("signing", ranked).await;

    let sent = http.sent();
    let first = sent[0].data()["texts"][0].as_str().unwrap_or_default().chars().count();
    assert!(first <= 2000, "{first} characters sent");
    Ok(())
}
