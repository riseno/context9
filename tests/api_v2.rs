mod support;

use std::collections::BTreeSet;

use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use context9_core::{NOT_FOUND_TEXT, format_context};
use context9_parser::count_tokens;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use support::{every_snippet, fake_embeddings, seed_demo, seed_sections};

/// Every key path in `value`; arrays contribute their first element's keys.
fn key_paths(value: &Value, prefix: &str, paths: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let path = format!("{prefix}.{key}");
                key_paths(child, &path, paths);
                paths.insert(path);
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                key_paths(first, &format!("{prefix}[]"), paths);
            }
        }
        _ => {}
    }
}

fn keys_of(value: &Value) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    key_paths(value, "", &mut paths);
    paths
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/contract/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("fixture JSON")
}

#[laravel::test]
async fn search_returns_contract_shape(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    let response = app.get("/api/v2/libs/search?libraryName=demo&query=routing").await;

    response.assert_ok();
    let body = response.json();
    // context9 has no benchmark scores, and upstream's client treats the key as optional.
    let mut expected = keys_of(&fixture("libs_search.json"));
    expected.remove(".results[].benchmarkScore");
    assert_eq!(keys_of(&body), expected);
    assert_eq!(body["results"][0]["id"], "/acme/demo");
    assert_eq!(body["results"][0]["trustScore"], 8.0);
    assert_eq!(body["searchFilterApplied"], false);
    Ok(())
}

#[laravel::test(app = every_snippet)]
async fn context_defaults_to_text(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    let response = app.get("/api/v2/context?libraryId=/acme/demo&query=routing").await;

    response
        .assert_ok()
        .assert_header_contains("content-type", "text/plain");
    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("id"),
        query: "routing".to_owned(),
        language: None,
        version: None,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await? else {
        panic!("not found");
    };
    assert_eq!(answer.snippets.len(), 2);
    assert_eq!(response.text(), format_context(&answer.snippets, None));
    Ok(())
}

#[laravel::test(app = every_snippet)]
async fn the_text_answer_has_one_heading_per_section(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    seed_sections(3, 40).await?;

    for (library, sections) in [("/acme/demo", 1), ("/acme/big", 3)] {
        let response = app
            .get(format!("/api/v2/context?libraryId={library}&query=routing"))
            .await;

        response.assert_ok();
        let text = response.text();
        let headings = text.lines().filter(|line| line.starts_with("### ")).count();
        assert_eq!(headings, sections, "{text}");
    }
    Ok(())
}

#[laravel::test(app = every_snippet)]
async fn context_json_matches_fixture_keys(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=routing&type=json")
        .await;

    response.assert_ok();
    let body = response.json();
    assert_eq!(keys_of(&body), keys_of(&fixture("context.json")));
    assert_eq!(body["libraryId"], "/acme/demo");
    assert_eq!(
        body["codeSnippets"][0]["codeList"][0]["code"],
        "route.get(\"/\", home);"
    );
    assert_eq!(body["codeSnippets"][0]["sourceFile"], "docs/routing.md");
    let ranks = [&body["codeSnippets"][0]["rank"], &body["infoSnippets"][0]["rank"]];
    assert_eq!(
        BTreeSet::from(ranks.map(|rank| rank.as_u64())),
        BTreeSet::from([Some(1), Some(2)])
    );
    Ok(())
}

#[laravel::test]
async fn context_unknown_library_is_404_with_error_body(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let response = app.get("/api/v2/context?libraryId=/acme/missing&query=routing").await;

    response.assert_not_found();
    assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_404.json")));
    assert_eq!(response.json()["error"], "library_not_found");
    assert_eq!(response.json()["message"], NOT_FOUND_TEXT);
    Ok(())
}

#[laravel::test]
async fn blank_and_missing_params_are_400(app: Application) -> laravel::Result<()> {
    let cases = [
        (
            "/api/v2/libs/search?libraryName=demo&query=%20",
            "validation_error",
            "query must not be empty",
        ),
        (
            "/api/v2/libs/search?query=routing",
            "validation_error",
            "libraryName must not be empty",
        ),
        (
            "/api/v2/libs/search?libraryName=&query=routing",
            "validation_error",
            "libraryName must not be empty",
        ),
        (
            "/api/v2/context?libraryId=%20&query=routing",
            "validation_error",
            "libraryId must not be empty",
        ),
        (
            "/api/v2/context?libraryId=/acme/demo&query=",
            "validation_error",
            "query must not be empty",
        ),
        (
            "/api/v2/context?libraryId=not-an-id&query=routing",
            "invalid_library_id",
            "Invalid library ID \"not-an-id\". Use the form /owner/repo or /owner/repo/version.",
        ),
    ];
    for (url, code, message) in cases {
        let response = app.get(url).await;
        response.assert_bad_request();
        assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_400.json")), "{url}");
        assert_eq!(response.json()["error"], code, "{url}");
        assert_eq!(response.json()["message"], message, "{url}");
    }
    Ok(())
}

#[laravel::test]
async fn version_fallback_adds_note_header(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    let text = app.get("/api/v2/context?libraryId=/acme/demo/v9&query=routing").await;
    let json = app
        .get("/api/v2/context?libraryId=/acme/demo&version=v9&query=routing&type=json")
        .await;

    assert!(
        text.text()
            .starts_with("Note: version v9 is not indexed; showing latest.\n\n### Routing"),
        "{}",
        text.text()
    );
    assert_eq!(
        json.json()["version"],
        serde_json::json!({ "libraryId": "/acme/demo", "requested": "v9", "served": "latest", "status": "fallback" })
    );
    Ok(())
}

#[laravel::test]
async fn throttles_after_60_requests(app: Application) -> laravel::Result<()> {
    // The bucket refills one request a second, so a slow run would otherwise get one back.
    app.freeze_time();
    for _ in 0..60 {
        app.get("/api/v2/libs/search?libraryName=demo&query=routing")
            .await
            .assert_ok();
    }

    let response = app.get("/api/v2/libs/search?libraryName=demo&query=routing").await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_429.json")));
    assert_eq!(response.json()["error"], "rate_limited");
    Ok(())
}

/// The text `/v2/context` answers `/acme/big` with `tokens`.
async fn big(app: &Application, tokens: &str) -> String {
    let response = app
        .get(format!("/api/v2/context?libraryId=/acme/big&query=routing{tokens}"))
        .await;
    response.assert_ok();
    response.text().to_owned()
}

#[laravel::test]
async fn tokens_raises_the_default(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_sections(40, 1200).await?;

    let default = big(&app, "").await;
    let raised = big(&app, "&tokens=12000").await;

    assert!(raised.matches("### ").count() > default.matches("### ").count());
    assert!(count_tokens(&raised) <= 12_000);
    assert_eq!(big(&app, "&tokens=").await, default);
    Ok(())
}

#[laravel::test]
async fn tokens_is_clamped(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_sections(40, 3200).await?;

    let least = big(&app, "&tokens=1000").await;
    assert!(count_tokens(&least) <= 1000);
    for tokens in ["&tokens=0", "&tokens=-5"] {
        assert_eq!(big(&app, tokens).await, least, "{tokens}");
    }
    let most = big(&app, "&tokens=20000").await;
    assert!((15_000..=20_000).contains(&count_tokens(&most)));
    assert_eq!(big(&app, "&tokens=10000000").await, most);

    let response = app
        .get("/api/v2/context?libraryId=/acme/big&query=routing&tokens=abc")
        .await;
    response.assert_bad_request();
    assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_400.json")));
    assert_eq!(response.json()["error"], "invalid_request");
    assert_eq!(response.json()["message"], "tokens must be an integer");
    Ok(())
}

/// The phases of an answer's `Server-Timing` header, with their milliseconds.
fn server_timing(response: &TestResponse) -> Vec<(String, f64)> {
    let header = response.header("server-timing").expect("a Server-Timing header");
    header
        .split(", ")
        .map(|entry| {
            let (name, millis) = entry.split_once(";dur=").expect("name;dur=millis");
            (name.to_owned(), millis.parse().expect("milliseconds"))
        })
        .collect()
}

#[laravel::test]
async fn server_timing_names_the_phases_that_ran(app: Application) -> laravel::Result<()> {
    // What a loaded machine may spend between phases, past the 5 ms allowed.
    const SLACK_MS: f64 = 20.0;
    let _http = fake_embeddings();
    seed_demo().await?;
    let url = "/api/v2/context?libraryId=/acme/demo&query=a-secret-question";

    let uncached = app.get(url).await;
    uncached.assert_ok();
    let phases = server_timing(&uncached);
    let names: Vec<&str> = phases.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["total", "cache", "embed", "sql", "rank"]);
    let (total, sum) = (phases[0].1, phases[1..].iter().map(|(_, millis)| millis).sum::<f64>());
    assert!((total - sum).abs() <= 5.0 + SLACK_MS, "{phases:?}");

    let cached = app.get(url).await;
    cached.assert_ok();
    let names: Vec<String> = server_timing(&cached).into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["total", "cache"]);

    for response in [uncached, cached] {
        let header = response.header("server-timing").expect("a Server-Timing header");
        assert!(!header.contains("secret"), "{header}");
    }
    Ok(())
}
