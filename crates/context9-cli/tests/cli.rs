use std::process::{Output, Stdio};
use std::sync::{Arc, Mutex};

use context9_core::{SearchResponse, format_search_results};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;

/// An HTTP server that answers every request with one response and records each request target.
struct Mock {
    api_url: String,
    targets: Arc<Mutex<Vec<String>>>,
}

impl Mock {
    async fn start(status: u16, content_type: &'static str, body: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let api_url = format!("http://{}/api", listener.local_addr().expect("address"));
        let targets = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&targets);
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buffer = [0; 1024];
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    let Ok(read @ 1..) = stream.read(&mut buffer).await else {
                        break;
                    };
                    head.extend_from_slice(&buffer[..read]);
                }
                let head = String::from_utf8_lossy(&head);
                let target = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                seen.lock().expect("lock").push(target);
                let response = format!(
                    "HTTP/1.1 {status} Mock\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        Self { api_url, targets }
    }

    fn targets(&self) -> Vec<String> {
        self.targets.lock().expect("lock").clone()
    }
}

fn fixture(name: &str) -> String {
    let path = format!("{}/../../tests/fixtures/contract/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).expect("fixture")
}

async fn run(api_url: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_context9"))
        .arg("--api-url")
        .arg(api_url)
        .args(args)
        .output()
        .await
        .expect("run context9")
}

/// Runs `context9 mcp`, sends `messages` as lines on stdin, and returns the JSON lines it wrote.
async fn mcp(api_url: &str, messages: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_context9"))
        .env("CONTEXT9_API_URL", api_url)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn context9 mcp");
    let mut stdin = child.stdin.take().expect("stdin");
    for message in messages {
        stdin.write_all(format!("{message}\n").as_bytes()).await.expect("write");
    }
    drop(stdin);
    let output = child.wait_with_output().await.expect("wait");
    String::from_utf8(output.stdout)
        .expect("utf-8")
        .lines()
        .map(|line| serde_json::from_str(line).expect("one JSON value per line"))
        .collect()
}

fn tools_call(name: &str, arguments: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name, "arguments": arguments } })
}

#[tokio::test]
async fn search_prints_contract_text() {
    let body = fixture("libs_search.json");
    let mock = Mock::start(200, "application/json", body.clone()).await;

    let output = run(&mock.api_url, &["search", "pino", "--query", "redact secrets"]).await;

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let response: SearchResponse = serde_json::from_str(&body).expect("fixture");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        format_search_results(&response.results)
    );
    let target = &mock.targets()[0];
    assert!(target.starts_with("/api/v2/libs/search?"), "{target}");
    assert!(
        target.contains("libraryName=pino") && target.contains("query=redact"),
        "{target}"
    );
}

#[tokio::test]
async fn docs_prints_api_body() {
    let body = fixture("context.txt");
    let mock = Mock::start(200, "text/plain; charset=utf-8", body.clone()).await;

    let output = run(
        &mock.api_url,
        &["docs", "/acme/demo", "routing", "--language", "rust", "--version", "v2"],
    )
    .await;

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), body.trim_end());
    let target = &mock.targets()[0];
    assert!(target.starts_with("/api/v2/context?"), "{target}");
    for param in [
        "libraryId=%2Facme%2Fdemo",
        "query=routing",
        "language=rust",
        "version=v2",
    ] {
        assert!(target.contains(param), "{param} in {target}");
    }
}

#[tokio::test]
async fn mcp_lists_two_tools_and_calls_through() {
    let mock = Mock::start(
        200,
        "text/plain; charset=utf-8",
        "### Routing\n\nSource: x\n\nRoutes.".to_owned(),
    )
    .await;

    let replies = mcp(
        &mock.api_url,
        &[
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
            json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
            tools_call(
                "query-docs",
                json!({ "libraryId": "/acme/demo", "question": "routing", "tokens": 8000 }),
            ),
        ],
    )
    .await;

    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "context9");
    let names: Vec<&str> = replies[1]["result"]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(names, ["resolve-library-id", "query-docs"]);
    assert_eq!(replies[2]["result"]["isError"], false);
    assert_eq!(
        replies[2]["result"]["content"][0]["text"],
        "### Routing\n\nSource: x\n\nRoutes."
    );
    let targets = mock.targets();
    assert_eq!(targets.len(), 1);
    assert!(
        targets[0].starts_with("/api/v2/context?")
            && targets[0].contains("query=routing")
            && targets[0].contains("tokens=8000"),
        "{targets:?}"
    );
}

#[tokio::test]
async fn api_error_becomes_tool_error() {
    let body = json!({ "error": "library_not_found", "message": "No documentation found for this library ID." });
    let mock = Mock::start(404, "application/json", body.to_string()).await;

    let replies = mcp(
        &mock.api_url,
        &[tools_call(
            "query-docs",
            json!({ "libraryId": "/acme/missing", "query": "routing" }),
        )],
    )
    .await;

    assert_eq!(replies[0]["result"]["isError"], true);
    assert_eq!(
        replies[0]["result"]["content"][0]["text"],
        "No documentation found for this library ID."
    );
}

#[tokio::test]
async fn unreachable_api_names_the_url() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let api_url = format!("http://{}/api", listener.local_addr().expect("address"));
    drop(listener);

    let replies = mcp(
        &api_url,
        &[tools_call(
            "resolve-library-id",
            json!({ "query": "logging", "libraryName": "pino" }),
        )],
    )
    .await;
    let output = run(&api_url, &["docs", "/acme/demo", "routing"]).await;

    assert_eq!(replies[0]["result"]["isError"], true);
    let text = replies[0]["result"]["content"][0]["text"].as_str().unwrap_or_default();
    assert!(text.contains(&api_url), "{text}");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains(&api_url));
}
