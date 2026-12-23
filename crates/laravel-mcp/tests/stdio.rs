mod support;

use laravel_mcp::{MODERN, serve_lines};
use serde_json::{Value, json};
use support::server;

async fn run(lines: &[Value]) -> Vec<Value> {
    let input: String = lines.iter().map(|line| format!("{line}\n\n")).collect();
    let mut output = Vec::new();
    serve_lines(&server(), input.as_bytes(), &mut output)
        .await
        .expect("serve");
    String::from_utf8(output)
        .expect("utf-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON value per line"))
        .collect()
}

#[tokio::test]
async fn serve_lines_answers_each_line() {
    let replies = run(&[
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "echo", "arguments": { "text": "hi" } } }),
    ])
    .await;

    assert_eq!(replies.len(), 2);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[1]["id"], 2);
    assert_eq!(replies[1]["result"]["content"][0]["text"], "hi");
}

#[tokio::test]
async fn serve_lines_ignores_notifications() {
    let replies = run(&[
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 7, "method": "ping" }),
    ])
    .await;

    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["id"], 7);
}

/// stdio has no HTTP headers, so a modern request is checked only for its version.
#[tokio::test]
async fn serve_lines_accepts_modern_requests_without_headers() {
    let meta = |version: &str| json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": version } });
    let replies = run(&[
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": meta(MODERN) }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": meta("2030-01-01") }),
    ])
    .await;

    assert_eq!(replies[0]["result"]["tools"][0]["name"], "echo");
    assert_eq!(replies[1]["error"]["code"], -32022);
}
