mod support;

use std::time::Duration;

use app::ai::{self, Input};
use app::models::{User, api_key};
use app::observability::{alerts, ops};
use app::retrieval::shed::{self, Admitted, EmbedPermit, Mode};
use laravel::db::{self, col};
use laravel::foundation::ApplicationBuilder;
use laravel::http::client;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;
use support::{fake_embeddings, seed_demo, stuck_server};

const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";
const DEGRADED: &str = "x-context9-degraded";
const SLOW: Duration = Duration::from_secs(9);
const FAST: Duration = Duration::from_millis(50);

/// The database store, a slot for every key and no reused query vectors, so each miss embeds.
fn store() -> ApplicationBuilder {
    app::testing::configure().with_envs([
        ("CACHE_STORE", "database"),
        ("CACHE_RESPONSE_MAX_ENTRIES", "1099511627776"),
        ("EMBEDDINGS_QUERY_CACHE_SECONDS", "0"),
        ("LIMIT_ANON_PER_MINUTE", "1000"),
    ])
}

fn shedding() -> Application {
    store().create()
}

/// Query vectors reused, as in production.
fn reused_vectors() -> Application {
    store().with_env("EMBEDDINGS_QUERY_CACHE_SECONDS", "600").create()
}

/// Four calls a minute for each anonymous network, so the throttle shows within a few steps.
fn throttled() -> Application {
    store().with_env("LIMIT_ANON_PER_MINUTE", "4").create()
}

/// Context answers kept for none of the time.
fn caching_off() -> Application {
    store().with_env("CACHE_RESPONSE_SECONDS", "0").create()
}

/// An embeddings server that never answers: the first attempt and the retry each time out, and
/// the query is given up on after a second.
fn stuck_embedder() -> Application {
    store()
        .with_env("EMBEDDINGS_URL", format!("http://127.0.0.1:{}/v1", stuck_server()))
        .with_env("EMBEDDINGS_QUERY_TIMEOUT_SECONDS", "1")
        .with_env("EMBEDDINGS_QUERY_FIRST_TIMEOUT_MS", "500")
        .create()
}

/// Both of the embedder's permits, as two embeddings in flight hold them.
async fn hold_permits() -> laravel::Result<Vec<EmbedPermit>> {
    let mut held = Vec::new();
    while let Some(permit) = shed::embed_permit().await? {
        held.push(permit);
    }
    assert_eq!(held.len(), 2);
    Ok(held)
}

/// `count` more requests in flight, keyed so the gate lets in up to 128.
async fn fill(held: &mut Vec<Admitted>, count: usize) -> laravel::Result<()> {
    for _ in 0..count {
        held.push(shed::admit(true).await?.expect("room in the gate"));
    }
    Ok(())
}

async fn key() -> laravel::Result<String> {
    let user = User::factory().create().await?;
    Ok(api_key::issue(&user, None).await?.0)
}

fn query(text: &str) -> String {
    format!("/api/v2/context?libraryId=/acme/demo&query={text}")
}

/// `query-docs` for `/acme/demo`, as a response, for its headers.
async fn query_docs(app: &Application, query: &str) -> TestResponse {
    app.post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "query-docs", "arguments": { "libraryId": "/acme/demo", "query": query } },
        }))
        .await
}

/// What a caller saw: its status, and whether the answer was made by full text alone.
fn seen(response: &TestResponse) -> String {
    match response.header(DEGRADED) {
        Some(degraded) => format!("{} {degraded}", response.status().as_u16()),
        None => response.status().as_u16().to_string(),
    }
}

/// The answers kept in the cache table under `slot`, `response` for normal ones.
async fn stored(slot: &str) -> laravel::Result<u64> {
    db::table("cache")
        .filter(col("key").contains(format!("{slot}:")))
        .count()
        .await
}

#[laravel::test(app = shedding)]
async fn with_no_free_permit_the_answer_is_lexical_and_marked(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    let _held = hold_permits().await?;

    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_see("### Routing")
        .assert_header(DEGRADED, "lexical")
        .assert_header_missing("etag")
        .assert_header_missing("cache-control");
    let mcp = query_docs(&app, "routing handlers").await;
    mcp.assert_ok().assert_header(DEGRADED, "lexical");
    assert_eq!(mcp.json()["result"]["isError"], false, "{}", mcp.text());

    http.assert_nothing_sent();
    assert_eq!(shed::mode().await?, Mode::Lexical);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn a_busy_embedder_sheds_only_while_it_is_busy(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.freeze_time();
    let held = hold_permits().await?;
    assert_eq!(shed::mode().await?, Mode::Lexical);
    app.get(CONTEXT).await.assert_header(DEGRADED, "lexical");

    drop(held);
    assert_eq!(shed::mode().await?, Mode::Normal);
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header_missing(DEGRADED)
        .assert_header_present("etag");
    http.assert_sent_count(1);
    Ok(())
}

/// Full text alone finding nothing says nothing of a served library: it answers as busy, never as
/// a library without documentation.
#[laravel::test(app = shedding)]
async fn a_shed_query_nothing_matches_is_busy_not_missing(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let _held = hold_permits().await?;

    app.get(query("zebra"))
        .await
        .assert_status(503)
        .assert_header(DEGRADED, "lexical")
        .assert_header_present("retry-after")
        .assert_see("Try again shortly");

    let mcp = query_docs(&app, "zebra").await;
    assert_eq!(mcp.json()["result"]["isError"], false, "{}", mcp.text());
    mcp.assert_see("Try again shortly")
        .assert_dont_see("No documentation found");
    assert_eq!(stored("response").await?, 0);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn a_failed_embedding_keeps_no_degraded_answer(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let _down = client::fake().with("*/embeddings", 503);

    app.get(CONTEXT).await.assert_ok().assert_header(DEGRADED, "lexical");

    assert_eq!(shed::mode().await?, Mode::Normal);
    assert_eq!((stored("response").await?, stored("degraded").await?), (0, 0));
    Ok(())
}

#[laravel::test(app = caching_off)]
async fn caching_off_keeps_no_degraded_answer(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let _held = hold_permits().await?;

    app.get(CONTEXT).await.assert_ok().assert_header(DEGRADED, "lexical");

    assert_eq!(stored("degraded").await?, 0);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn a_slow_embedder_flips_to_lexical_and_recovers(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.freeze_time();
    for _ in 0..20 {
        shed::record_embed(SLOW).await?;
    }
    assert_eq!(shed::embed_p95().await?, Some(SLOW));

    app.get(CONTEXT).await.assert_ok().assert_header(DEGRADED, "lexical");
    http.assert_nothing_sent();

    for _ in 0..20 {
        shed::record_embed(FAST).await?;
    }
    app.travel(29.seconds());
    assert_eq!(shed::mode().await?, Mode::Lexical);
    app.travel(2.seconds());
    assert_eq!(shed::mode().await?, Mode::Normal);
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header_missing(DEGRADED)
        .assert_header_present("etag");
    http.assert_sent_count(1);

    // Nothing is embedded while lexical: the slow ones are used up when they trip it, so it
    // recovers with none newer, and the first slow one after trips it again.
    for _ in 0..20 {
        shed::record_embed(SLOW).await?;
    }
    assert_eq!(shed::mode().await?, Mode::Lexical);
    app.travel(31.seconds());
    assert_eq!(shed::mode().await?, Mode::Normal);
    shed::record_embed(SLOW).await?;
    assert_eq!(shed::mode().await?, Mode::Lexical);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn the_p95_is_of_the_last_twenty(_app: Application) -> laravel::Result<()> {
    assert_eq!(shed::embed_p95().await?, None);
    for _ in 0..20 {
        shed::record_embed(SLOW).await?;
    }
    for _ in 0..18 {
        shed::record_embed(FAST).await?;
    }
    // Two slow ones in twenty are the 19th of 20; one is not.
    assert_eq!(shed::embed_p95().await?, Some(SLOW));
    shed::record_embed(FAST).await?;
    assert_eq!(shed::embed_p95().await?, Some(FAST));
    assert_eq!(shed::mode().await?, Mode::Normal);

    for _ in 0..2 {
        shed::record_embed(SLOW).await?;
    }
    assert_eq!(shed::mode().await?, Mode::Lexical);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn cache_hits_are_served_in_every_mode(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    let first = app.get(CONTEXT).await;
    first.assert_ok().assert_header_missing(DEGRADED);
    let etag = first.header("etag").expect("an ETag").to_owned();
    let hit = async || {
        let response = app.get(CONTEXT).await;
        response
            .assert_ok()
            .assert_header("etag", &etag)
            .assert_header_missing(DEGRADED);
        assert_eq!(response.text(), first.text());
        let mcp = query_docs(&app, "routing").await;
        mcp.assert_ok().assert_header_missing(DEGRADED);
        assert_eq!(mcp.json()["result"]["content"][0]["text"], first.text());
    };

    hit().await;
    let held = hold_permits().await?;
    assert_eq!(shed::mode().await?, Mode::Lexical);
    hit().await;
    drop(held);
    for _ in 0..20 {
        shed::record_embed(SLOW).await?;
    }
    assert_eq!(shed::mode().await?, Mode::Lexical);
    hit().await;

    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = shedding)]
async fn anonymous_503_comes_before_keyed_503(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let key = key().await?;
    let mut held = Vec::new();

    fill(&mut held, 63).await?;
    app.get(CONTEXT).await.assert_ok();

    fill(&mut held, 1).await?;
    let refused = app.get(CONTEXT).await;
    refused.assert_status(503).assert_header("retry-after", "5");
    assert_eq!(refused.json()["error"], "busy");
    // Before the session too: a page turned away starts none.
    app.get("/")
        .await
        .assert_status(503)
        .assert_header("retry-after", "5")
        .assert_header_missing("set-cookie");
    let mcp = query_docs(&app, "routing").await;
    mcp.assert_status(503).assert_header("retry-after", "5");
    assert_eq!(mcp.json()["error"]["code"], -32005, "{}", mcp.text());
    app.get(CONTEXT).token(&key).await.assert_ok();
    // A key is told by its prefix before it is checked: a forged one gets the guard's 401.
    let forged = format!("{}{}", api_key::PREFIX, laravel::str::random(43));
    app.get(CONTEXT).token(&forged).await.assert_unauthorized();

    fill(&mut held, 64).await?;
    app.get(CONTEXT)
        .token(&key)
        .await
        .assert_status(503)
        .assert_header("retry-after", "5");
    app.get("/up").await.assert_ok();

    drop(held);
    app.get(CONTEXT).await.assert_ok();
    Ok(())
}

#[laravel::test(app = shedding)]
async fn degraded_answers_are_never_stored_as_normal(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.freeze_time();
    let held = hold_permits().await?;

    let first = app.get(CONTEXT).await;
    first.assert_ok().assert_header(DEGRADED, "lexical");
    assert_eq!((stored("response").await?, stored("degraded").await?), (0, 1));

    // Kept a minute under its own key: the next lexical caller gets it without a ranking.
    db::query!("UPDATE snippets SET description = 'Changed since.'")
        .update()
        .await?;
    app.travel(59.seconds());
    let kept = app.get(CONTEXT).await;
    kept.assert_ok().assert_header(DEGRADED, "lexical");
    assert_eq!(kept.text(), first.text());
    app.travel(2.seconds());
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header(DEGRADED, "lexical")
        .assert_see("Changed since.");

    // Its degraded answer is still kept, and a normal query never reads it.
    drop(held);
    app.get(CONTEXT)
        .await
        .assert_ok()
        .assert_header_missing(DEGRADED)
        .assert_header_present("etag")
        .assert_see("Changed since.");
    http.assert_sent_count(1);
    assert_eq!(stored("response").await?, 1);
    Ok(())
}

#[laravel::test(app = reused_vectors)]
async fn a_reused_query_vector_needs_no_permit(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    app.get(CONTEXT).await.assert_ok();
    let _held = hold_permits().await?;

    // Another answer of the same query: the vector is the one embedded for the text.
    app.get(format!("{CONTEXT}&type=json"))
        .await
        .assert_ok()
        .assert_header_missing(DEGRADED)
        .assert_header_present("etag");
    app.get(query("handlers"))
        .await
        .assert_ok()
        .assert_header(DEGRADED, "lexical");

    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = stuck_embedder)]
async fn a_permit_is_given_back_when_the_embedding_times_out(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    app.get(CONTEXT).await.assert_ok().assert_header(DEGRADED, "lexical");

    let p95 = shed::embed_p95().await?.expect("the embedding was timed");
    assert!(p95 >= Duration::from_secs(1), "{p95:?}");
    drop(hold_permits().await?);
    Ok(())
}

#[laravel::test(app = stuck_embedder)]
async fn a_timed_out_embedding_nothing_matches_is_busy_not_an_error(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    let mcp = query_docs(&app, "zebra").await;
    mcp.assert_ok()
        .assert_header(DEGRADED, "lexical")
        .assert_see("Try again shortly");
    assert_eq!(mcp.json()["result"]["isError"], false, "{}", mcp.text());

    app.get(query("zebra"))
        .await
        .assert_status(503)
        .assert_header(DEGRADED, "lexical")
        .assert_header_present("retry-after")
        .assert_see("Try again shortly");
    assert_eq!((stored("response").await?, stored("degraded").await?), (0, 0));
    Ok(())
}

#[laravel::test(app = throttled)]
async fn the_order_is_cache_then_lexical_then_503_then_429(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    app.freeze_time();
    let key = key().await?;
    app.get(CONTEXT).with_ip([198, 51, 100, 1]).await.assert_ok();
    app.get(query("handlers")).with_ip([198, 51, 100, 2]).await.assert_ok();
    let mut asked = 0;
    let mut step = async || {
        asked += 1;
        let fresh = query(&format!("routing%20{asked}"));
        [
            seen(&app.get(CONTEXT).with_ip([198, 51, 100, 1]).await),
            seen(&app.get(&fresh).with_ip([198, 51, 100, 2]).await),
            seen(&app.get(format!("{fresh}%20keyed")).token(&key).await),
        ]
    };
    let mut seen_at = Vec::new();

    seen_at.push(("idle", step().await));
    let permits = hold_permits().await?;
    seen_at.push(("the embedder is busy", step().await));
    let mut in_flight = Vec::new();
    fill(&mut in_flight, 64).await?;
    seen_at.push(("64 requests in flight", step().await));
    fill(&mut in_flight, 64).await?;
    seen_at.push(("128 requests in flight", step().await));
    drop(in_flight);
    // The calls turned away spent none of their callers' quota: each network has one call left.
    step().await;
    seen_at.push(("past the anonymous quota", step().await));
    drop(permits);

    let expected = [
        ("idle", ["200", "200", "200"]),
        ("the embedder is busy", ["200", "200 lexical", "200 lexical"]),
        ("64 requests in flight", ["503", "503", "200 lexical"]),
        ("128 requests in flight", ["503", "503", "503"]),
        ("past the anonymous quota", ["429", "429", "200 lexical"]),
    ];
    assert_eq!(seen_at, expected.map(|(load, seen)| (load, seen.map(str::to_owned))));
    Ok(())
}

fn budgeted() -> Application {
    store()
        .with_env("QUERY_EMBED_TOKENS_PER_DAY", "100")
        .with_env("METRICS_TOKEN", "metrics-token-of-32-characters-00")
        .create()
}

/// An embeddings server that says each request cost `tokens`.
fn charging(tokens: u64) -> client::HttpFake {
    client::fake().with("*/embeddings", move |_: &client::Request| {
        json!({ "data": [{ "index": 0, "embedding": vec![0.1; 768] }],
                "usage": { "prompt_tokens": tokens, "total_tokens": tokens } })
    })
}

async fn budget_alerted() -> laravel::Result<bool> {
    let alerts = alerts::evaluate(&ops::snapshot().await?);
    Ok(alerts.iter().any(|alert| alert.rule() == "query_budget_low"))
}

#[laravel::test(app = budgeted)]
async fn past_the_days_token_budget_queries_go_lexical_and_indexing_still_embeds(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    let http = charging(120);
    seed_demo().await?;

    assert_eq!(seen(&app.get(query("routing")).await), "200");
    assert_eq!(seen(&app.get(query("routes")).await), "200 lexical");
    http.assert_sent_count(1);

    ai::embed(&["a document".to_owned()], Input::Document).await?;
    http.assert_sent_count(2);

    app.get("/metrics")
        .token("metrics-token-of-32-characters-00")
        .await
        .assert_ok()
        .assert_see("context9_query_embed_tokens_today 120")
        .assert_see("context9_query_embed_token_budget 100");

    app.travel(1.day());
    assert_eq!(seen(&app.get(query("routers")).await), "200", "a new day's budget");
    Ok(())
}

#[laravel::test(app = budgeted)]
async fn the_budget_alerts_at_80_percent(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    seed_demo().await?;
    {
        let _http = charging(79);
        app.get(query("routing")).await.assert_ok();
    }
    assert!(!budget_alerted().await?, "79 of 100");

    let _http = charging(1);
    app.get(query("routes")).await.assert_ok();

    assert!(budget_alerted().await?, "80 of 100");
    Ok(())
}

/// A provider that reports no usage is charged an estimate, so the budget still holds.
#[laravel::test(app = budgeted)]
async fn unreported_usage_is_estimated(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let _http = fake_embeddings();
    seed_demo().await?;

    let long = "routing%20".repeat(60);
    assert_eq!(seen(&app.get(query(&long)).await), "200");
    assert_eq!(seen(&app.get(query("routes")).await), "200 lexical");
    Ok(())
}
