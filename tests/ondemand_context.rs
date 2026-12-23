mod support;

use app::models::{Library, LibraryVersion};
use app::ondemand::status;
use app::workflows::IndexLibraryVersion;
use context9_core::NOT_FOUND_TEXT;
use laravel::http::client::{self, HttpFake};
use laravel::model::update;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::workflow;
use serde_json::{Value, json};
use support::git::Repo;
use support::{MIT, fake_embeddings, seed_demo};

fn on(envs: &[(&str, &str)]) -> Application {
    envs.iter()
        .fold(
            app::testing::configure().with_env("ONDEMAND_ENABLED", "true"),
            |app, (key, value)| app.with_env(*key, *value),
        )
        .create()
}

fn enabled() -> Application {
    on(&[])
}

fn one_per_ip() -> Application {
    on(&[("ONDEMAND_PER_IP_PER_HOUR", "1")])
}

fn mit() -> Value {
    json!({ "stargazers_count": 500, "license": { "spdx_id": "MIT" } })
}

/// Embeddings, and the GitHub API saying `/acme/widget` is MIT.
fn github(widget: Value) -> HttpFake {
    fake_embeddings().with("api.github.com/repos/acme/widget", widget)
}

async fn query_docs(app: &Application, library_id: &str) -> Value {
    let response = app
        .post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "query-docs", "arguments": { "libraryId": library_id, "query": "how do I render a form?" } },
        }))
        .await;
    response.assert_ok();
    response.json()["result"].clone()
}

async fn context(app: &Application, library_id: &str, json: bool) -> TestResponse {
    let format = if json { "&type=json" } else { "" };
    app.get(format!(
        "/api/v2/context?libraryId={library_id}&query=render%20a%20form{format}"
    ))
    .await
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

/// Points the registered `/acme/widget` at a local repository, as if GitHub served it.
async fn clone_from(repo: &Repo) -> laravel::Result<LibraryVersion> {
    let mut library = Library::first_where(Library::slug.eq("/acme/widget")).await?.unwrap();
    update!(library { repo_url: repo.url() }).await?;
    library.versions().first_or_fail().await
}

#[laravel::test(app = enabled)]
async fn unknown_id_over_mcp_says_indexing_without_is_error(app: Application) -> laravel::Result<()> {
    let _http = github(mit());
    let _workflows = workflow::fake();

    let result = query_docs(&app, "/acme/widget").await;
    assert_eq!(result["isError"], false);
    assert_eq!(text(&result), status::pending_text("/acme/widget", 90));
    Ok(())
}

#[laravel::test(app = enabled)]
async fn unknown_id_over_http_is_202_with_retry_after(app: Application) -> laravel::Result<()> {
    let _http = github(mit());
    let _workflows = workflow::fake();

    let response = context(&app, "/acme/widget", false).await;
    response
        .assert_status(202)
        .assert_header("retry-after", "90")
        .assert_header_contains("content-type", "text/plain");
    assert_eq!(response.text(), status::pending_text("/acme/widget", 90));

    let response = context(&app, "/acme/widget", true).await;
    response.assert_status(202).assert_header_present("retry-after");
    let body = response.json();
    assert_eq!(body["state"], "indexing");
    assert_eq!(body["libraryId"], "/acme/widget");
    assert!(body["retryAfter"].as_u64().is_some_and(|seconds| seconds >= 15));
    assert!(body["message"].as_str().unwrap().contains("is being indexed"));
    Ok(())
}

#[laravel::test(app = one_per_ip)]
async fn polling_does_not_restart_or_spend_quota(app: Application) -> laravel::Result<()> {
    let http = github(mit());
    let workflows = workflow::fake();

    for _ in 0..10 {
        let response = context(&app, "/acme/widget", false).await;
        response.assert_status(202);
        assert!(response.text().contains("is being indexed"));
        assert_eq!(query_docs(&app, "/acme/widget").await["isError"], false);
    }
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn after_the_run_finishes_the_same_call_returns_snippets(app: Application) -> laravel::Result<()> {
    let _http = github(mit());
    let workflows = workflow::fake();
    context(&app, "/acme/widget", false).await.assert_status(202);
    drop(workflows);

    let repo = Repo::new(&[
        (
            "docs/forms.md",
            "# Forms\n\nRender a form from a schema with the widget renderer.\n\n```js\nwidget.render(schema);\n```\n",
        ),
        ("LICENSE", MIT),
    ]);
    let version = clone_from(&repo).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let response = context(&app, "/acme/widget", false).await;
    response.assert_ok();
    assert!(response.text().contains("Source: "), "{}", response.text());
    let result = query_docs(&app, "/acme/widget").await;
    assert_eq!(result["isError"], false);
    assert!(text(&result).contains("widget.render(schema);"));
    Ok(())
}

fn retry_in_an_hour() -> Application {
    on(&[("ONDEMAND_RETRY_MINUTES", "60")])
}

#[laravel::test(app = retry_in_an_hour)]
async fn failed_then_retried(app: Application) -> laravel::Result<()> {
    let _http = github(mit());
    let workflows = workflow::fake();
    context(&app, "/acme/widget", false).await.assert_status(202);
    drop(workflows);

    let repo = Repo::new(&[("LICENSE", MIT)]);
    let version = clone_from(&repo).await?;
    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let response = context(&app, "/acme/widget", true).await;
    response.assert_status(202);
    let retry_after: u64 = response.header("retry-after").unwrap().parse().unwrap();
    assert!(retry_after > 3000, "{retry_after}");
    assert_eq!(response.json()["state"], "error");
    assert!(
        response.json()["message"]
            .as_str()
            .unwrap()
            .starts_with("Indexing /acme/widget failed: no documentation files found.")
    );
    let result = query_docs(&app, "/acme/widget").await;
    assert_eq!(result["isError"], false);
    assert!(text(&result).starts_with("Indexing /acme/widget failed"));

    let workflows = workflow::fake();
    app.travel(61.minutes());
    let response = context(&app, "/acme/widget", false).await;
    response.assert_status(202);
    assert!(response.text().contains("is being indexed"));
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn rejected_is_a_404_with_the_reason(app: Application) -> laravel::Result<()> {
    let _http = github(json!({ "stargazers_count": 500, "license": { "spdx_id": "BUSL-1.1" } }));
    let workflows = workflow::fake();
    let reason = status::rejected_text(
        "/acme/widget",
        "licence BUSL-1.1 is not an OSI-approved licence we index",
    );

    let response = context(&app, "/acme/widget", false).await;
    response.assert_not_found();
    assert_eq!(
        response.json(),
        json!({ "error": "library_not_found", "message": reason })
    );
    let result = query_docs(&app, "/acme/widget").await;
    assert_eq!(
        (result["isError"].as_bool(), text(&result)),
        (Some(true), reason.as_str())
    );
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_known_library_with_an_unknown_version_still_falls_back(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;

    let response = app.get("/api/v2/context?libraryId=/acme/demo/v9&query=routing").await;
    response.assert_ok();
    assert!(
        response
            .text()
            .starts_with("Note: version v9 is not indexed; showing latest.")
    );
    http.assert_not_sent(|request| request.url().contains("api.github.com"));
    Ok(())
}

#[laravel::test(app = enabled)]
async fn an_unknown_websites_id_is_a_plain_404(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    for id in ["/websites/docs.example.com", "/github.com/acme~widget"] {
        let response = context(&app, id, false).await;
        response.assert_not_found();
        assert_eq!(response.json()["message"], NOT_FOUND_TEXT);
        let result = query_docs(&app, id).await;
        assert_eq!(
            (result["isError"].as_bool(), text(&result)),
            (Some(true), NOT_FOUND_TEXT)
        );
    }
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = one_per_ip)]
async fn quota_exhausted_is_429_over_http_and_text_over_mcp(app: Application) -> laravel::Result<()> {
    let _http = github(mit()).with("api.github.com/repos/acme/gadget", mit());
    let _workflows = workflow::fake();
    context(&app, "/acme/widget", false).await.assert_status(202);

    let response = context(&app, "/acme/gadget", false).await;
    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(response.json()["error"], "rate_limited");

    let result = query_docs(&app, "/acme/gadget").await;
    assert_eq!(result["isError"], false);
    assert!(
        text(&result).starts_with("New libraries are being added at a limited rate."),
        "{}",
        text(&result)
    );
    Ok(())
}

#[laravel::test]
async fn disabled_keeps_todays_not_found(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    context(&app, "/acme/widget", false).await.assert_not_found();
    assert_eq!(query_docs(&app, "/acme/widget").await["isError"], true);
    http.assert_nothing_sent();
    Ok(())
}

fn full_with_one_per_ip() -> Application {
    on(&[("ONDEMAND_MAX_PENDING", "0"), ("ONDEMAND_PER_IP_PER_HOUR", "1")])
}

/// The reviewer's L1 probe: with the pending cap reached, `query-docs` read as "no such library"
/// and the lookup spent the network's one attempt, so the next was a 429.
#[laravel::test(app = full_with_one_per_ip)]
async fn a_full_queue_says_to_try_again_later(app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*", 404);

    let result = query_docs(&app, "/acme/widget").await;
    assert_eq!(result["isError"], false);
    assert!(
        text(&result).starts_with("New libraries are being added at a limited rate."),
        "{result}"
    );

    let response = context(&app, "/acme/other", false).await;
    response.assert_status(503).assert_header_present("retry-after");
    assert_eq!(response.json()["error"], "busy", "no quota was spent: not a 429");
    http.assert_nothing_sent();
    Ok(())
}
