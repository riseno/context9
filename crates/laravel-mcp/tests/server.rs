mod support;

use laravel_mcp::{Headers, LEGACY, MODERN, Reply};
use serde_json::{Value, json};
use support::server;

async fn send(message: Value) -> Reply {
    server().handle(&message.to_string(), &Headers::default()).await
}

fn body(reply: &Reply) -> &Value {
    reply.body.as_ref().expect("a body")
}

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

#[tokio::test]
async fn initialize_echoes_supported_version_and_falls_back() {
    let reply = send(request("initialize", json!({ "protocolVersion": "2025-06-18" }))).await;
    assert_eq!(reply.status, 200);
    let result = &body(&reply)["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["capabilities"], json!({ "tools": {} }));
    assert_eq!(result["serverInfo"], json!({ "name": "demo", "version": "1.2.3" }));
    assert_eq!(result["instructions"], "Use echo.");

    let reply = send(request("initialize", json!({ "protocolVersion": "1999-01-01" }))).await;
    assert_eq!(body(&reply)["result"]["protocolVersion"], LEGACY[0]);
}

#[tokio::test]
async fn tools_list_has_schema_and_annotations() {
    let reply = send(request("tools/list", json!({}))).await;

    let tools = &body(&reply)["result"]["tools"];
    assert_eq!(tools.as_array().map(Vec::len), Some(2));
    assert_eq!(tools[0]["name"], "echo");
    assert_eq!(tools[0]["title"], "Echo");
    assert_eq!(tools[0]["description"], "Returns its text.");
    assert_eq!(tools[0]["inputSchema"]["required"], json!(["text"]));
    assert_eq!(
        tools[0]["annotations"],
        json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false })
    );
    assert_eq!(tools[1]["annotations"]["openWorldHint"], true);
    assert_eq!(tools[1]["annotations"]["readOnlyHint"], false);
}

#[tokio::test]
async fn tools_call_returns_text_content() {
    let reply = send(request(
        "tools/call",
        json!({ "name": "echo", "arguments": { "text": "hi" } }),
    ))
    .await;

    assert_eq!(reply.status, 200);
    assert_eq!(body(&reply)["id"], 1);
    let result = &body(&reply)["result"];
    assert_eq!(result["content"], json!([{ "type": "text", "text": "hi" }]));
    assert_eq!(result["isError"], false);
}

#[tokio::test]
async fn tool_error_sets_is_error() {
    let reply = send(request("tools/call", json!({ "name": "fails" }))).await;

    let result = &body(&reply)["result"];
    assert_eq!(result["content"], json!([{ "type": "text", "text": "it broke" }]));
    assert_eq!(result["isError"], true);
}

#[tokio::test]
async fn unknown_tool_is_32602() {
    let reply = send(request("tools/call", json!({ "name": "nope", "arguments": {} }))).await;

    assert_eq!(reply.status, 200);
    assert_eq!(body(&reply)["error"]["code"], -32602);
    assert_eq!(body(&reply)["error"]["message"], "Unknown tool: nope");
}

#[tokio::test]
async fn bad_json_is_32700_with_400() {
    let reply = server().handle("{not json", &Headers::default()).await;

    assert_eq!(reply.status, 400);
    assert_eq!(body(&reply)["error"]["code"], -32700);
}

#[tokio::test]
async fn notification_gets_202_and_no_body() {
    let reply = send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await;

    assert_eq!(reply.status, 202);
    assert!(reply.body.is_none());
}

#[tokio::test]
async fn ping_returns_empty_result() {
    let reply = send(request("ping", json!({}))).await;

    assert_eq!(reply.status, 200);
    assert_eq!(body(&reply)["result"]["resultType"], "complete");
    let result = body(&reply)["result"].as_object().expect("object");
    assert!(
        result.keys().all(|key| key == "resultType" || key == "_meta"),
        "{result:?}"
    );
}

#[tokio::test]
async fn modern_header_mismatch_is_400_32020() {
    let message = request(
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": MODERN } }),
    )
    .to_string();
    let matching = Headers {
        protocol_version: Some(MODERN),
        method: Some("tools/list"),
        name: None,
    };

    let ok = server().handle(&message, &matching).await;
    assert_eq!(ok.status, 200);
    assert_eq!(body(&ok)["result"]["tools"][0]["name"], "echo");

    for headers in [
        Headers::default(),
        Headers {
            protocol_version: Some("2025-06-18"),
            ..matching
        },
        Headers {
            method: Some("ping"),
            ..matching
        },
    ] {
        let reply = server().handle(&message, &headers).await;
        assert_eq!(reply.status, 400);
        assert_eq!(body(&reply)["error"]["code"], -32020);
    }
}
