mod support;

use app::retrieval::{self, DEFAULT_SEARCH_LIMIT};
use context9_core::{NOT_FOUND_TEXT, format_search_results};
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::{every_snippet, fake_embeddings, seed_demo, seed_sections};

fn message(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

/// The `result` of a `tools/call`, after checking the HTTP status is 200.
async fn call(app: &Application, name: &str, arguments: Value) -> Value {
    let response = app
        .post("/mcp")
        .json(message("tools/call", json!({ "name": name, "arguments": arguments })))
        .await;
    response.assert_ok();
    response.json()["result"].clone()
}

#[laravel::test]
async fn tools_list_matches_definitions(app: Application) -> laravel::Result<()> {
    let response = app.post("/mcp").json(message("tools/list", json!({}))).await;

    response.assert_ok();
    let tools = response.json()["result"]["tools"].clone();
    assert_eq!(tools.as_array().map(Vec::len), Some(2));
    assert_eq!(tools[0]["name"], "resolve-library-id");
    assert_eq!(tools[0]["inputSchema"]["required"], json!(["query", "libraryName"]));
    assert_eq!(tools[1]["name"], "query-docs");
    assert_eq!(tools[1]["inputSchema"]["required"], json!(["libraryId", "query"]));
    for optional in ["language", "version"] {
        assert_eq!(tools[1]["inputSchema"]["properties"][optional]["type"], "string");
    }
    assert_eq!(
        tools[1]["annotations"],
        json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true })
    );
    Ok(())
}

#[laravel::test]
async fn resolve_returns_contract_text(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    let result = call(
        &app,
        "resolve-library-id",
        json!({ "query": "routing", "libraryName": "demo" }),
    )
    .await;

    let results = retrieval::resolve_libraries("demo", "routing", DEFAULT_SEARCH_LIMIT).await?;
    assert_eq!(results.len(), 1);
    assert_eq!(
        result["content"][0]["text"],
        format!("Available Libraries:\n\n{}", format_search_results(&results))
    );
    assert_eq!(result["isError"], false);
    Ok(())
}

#[laravel::test(app = every_snippet)]
async fn query_docs_returns_snippets_text(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    let result = call(
        &app,
        "query-docs",
        json!({ "libraryId": "/acme/demo", "query": "routing" }),
    )
    .await;

    let text = result["content"][0]["text"].as_str().expect("text");
    assert!(text.starts_with("### Routing"), "{text}");
    assert!(text.contains("```rust\nroute.get(\"/\", home);\n```"), "{text}");
    assert!(text.contains("\n\n--------------------------------\n\n"), "{text}");
    assert_eq!(result["isError"], false);
    Ok(())
}

#[laravel::test]
async fn aliases_are_accepted(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    let resolved = call(
        &app,
        "resolve-library-id",
        json!({ "question": "routing", "libraryName": "demo" }),
    )
    .await;
    let docs = call(
        &app,
        "query-docs",
        json!({ "libraryID": "/acme/demo", "userQuery": "routing" }),
    )
    .await;

    assert_eq!(resolved["isError"], false);
    assert!(
        resolved["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("/acme/demo"))
    );
    assert_eq!(docs["isError"], false);
    assert!(
        docs["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.starts_with("### Routing"))
    );
    Ok(())
}

#[laravel::test]
async fn blank_arguments_are_tool_errors(app: Application) -> laravel::Result<()> {
    let cases = [
        (
            "resolve-library-id",
            json!({ "query": " ", "libraryName": "demo" }),
            "query must not be empty",
        ),
        (
            "resolve-library-id",
            json!({ "query": "routing" }),
            "libraryName must not be empty",
        ),
        (
            "query-docs",
            json!({ "libraryId": "", "query": "routing" }),
            "libraryId must not be empty",
        ),
        (
            "query-docs",
            json!({ "libraryId": "/acme/demo", "query": "\n" }),
            "query must not be empty",
        ),
        (
            "query-docs",
            json!({ "libraryId": "acme/demo", "query": "routing" }),
            "/owner/repo",
        ),
    ];
    for (tool, arguments, message) in cases {
        let result = call(&app, tool, arguments.clone()).await;
        assert_eq!(result["isError"], true, "{tool} {arguments}");
        let text = result["content"][0]["text"].as_str().unwrap_or_default();
        assert!(text.contains(message), "{tool} {arguments}: {text}");
    }
    Ok(())
}

#[laravel::test]
async fn unknown_library_is_a_tool_error(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let result = call(
        &app,
        "query-docs",
        json!({ "libraryId": "/acme/missing", "query": "routing" }),
    )
    .await;

    assert_eq!(result["isError"], true);
    assert_eq!(result["content"][0]["text"], NOT_FOUND_TEXT);
    Ok(())
}

#[laravel::test]
async fn foreign_origin_is_403(app: Application) -> laravel::Result<()> {
    let list = message("tools/list", json!({}));

    let foreign = app
        .post("/mcp")
        .header("origin", "https://evil.example")
        .json(list.clone())
        .await;
    let own = app
        .post("/mcp")
        .header("origin", laravel::config().app.url.as_str())
        .json(list)
        .await;

    foreign.assert_forbidden();
    assert_eq!(foreign.json()["error"]["code"], -32003);
    own.assert_ok();
    Ok(())
}

#[laravel::test]
async fn get_is_405(app: Application) -> laravel::Result<()> {
    app.get("/mcp").await.assert_status(405).assert_header("allow", "POST");
    app.delete("/mcp").await.assert_status(405);
    Ok(())
}

#[laravel::test]
async fn throttles_after_60_requests(app: Application) -> laravel::Result<()> {
    for _ in 0..60 {
        app.post("/mcp").json(message("ping", json!({}))).await.assert_ok();
    }

    let response = app.post("/mcp").json(message("ping", json!({}))).await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(response.json()["error"]["code"], -32004);
    Ok(())
}

#[laravel::test]
async fn no_context7_branding_in_tool_text(app: Application) -> laravel::Result<()> {
    let tools = app.post("/mcp").json(message("tools/list", json!({}))).await.json();
    let initialize = app
        .post("/mcp")
        .json(message("initialize", json!({ "protocolVersion": "2025-06-18" })))
        .await
        .json();

    assert!(
        initialize["result"]["instructions"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    for text in [tools.to_string(), initialize.to_string()] {
        assert!(!text.to_lowercase().contains("context7"), "{text}");
    }
    Ok(())
}

#[laravel::test]
async fn query_docs_accepts_tokens(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_sections(40, 1200).await?;
    let ask = |tokens: Value| {
        call(
            &app,
            "query-docs",
            json!({ "libraryId": "/acme/big", "query": "routing", "tokens": tokens }),
        )
    };
    let sections = |result: &Value| {
        assert_eq!(result["isError"], false, "{result}");
        result["content"][0]["text"]
            .as_str()
            .expect("text")
            .matches("### ")
            .count()
    };

    let default = sections(&ask(Value::Null).await);
    assert!(sections(&ask(json!(12_000)).await) > default);
    assert!(sections(&ask(json!("1000")).await) < default);
    let invalid = ask(json!("many")).await;
    assert_eq!(invalid["isError"], true);
    assert_eq!(invalid["content"][0]["text"], "tokens must be an integer");

    let tools = app.post("/mcp").json(message("tools/list", json!({}))).await.json()["result"]["tools"].clone();
    let tokens = &tools[1]["inputSchema"]["properties"]["tokens"];
    assert_eq!(tokens["type"], "integer");
    assert_eq!(
        tokens["description"],
        "Maximum tokens of documentation to return (default 5000)."
    );
    Ok(())
}
