use laravel::axum::body::Bytes;
use laravel::http::HeaderMap;
use laravel::prelude::*;
use laravel_mcp::Headers;
use serde_json::{Value, json};

use crate::config::mcp::Mcp;
use crate::mcp_tools;

/// `POST /mcp`. Takes the raw body rather than `Request`, which answers a malformed JSON body with
/// its own 400 before the handler runs, where JSON-RPC needs a -32700 error.
pub async fn store(headers: HeaderMap, body: Bytes) -> Response {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());

    // Browsers send Origin; refusing unknown ones stops other sites from driving a local server.
    if let Some(origin) = headers.get("origin")
        && !origin.to_str().is_ok_and(origin_allowed)
    {
        let error = json!({ "jsonrpc": "2.0", "error": { "code": -32003, "message": "Origin not allowed." } });
        return respond(403, error);
    }

    let request = Headers {
        protocol_version: header("mcp-protocol-version"),
        method: header("mcp-method"),
        name: header("mcp-name"),
    };
    // A body that isn't UTF-8 becomes "", which fails to parse as JSON.
    let reply = mcp_tools::server()
        .handle(std::str::from_utf8(&body).unwrap_or_default(), &request)
        .await;

    match reply.body {
        Some(body) => respond(reply.status, body),
        None => ().with_status(reply.status),
    }
}

fn respond(status: u16, body: Value) -> Response {
    Json(body).with_status(status)
}

fn origin_allowed(origin: &str) -> bool {
    let config = laravel::config();
    let origin = origin.trim_end_matches('/');
    let app_url = &config.app.url;
    let host_start = app_url.find("://").map_or(0, |at| at + 3);
    let app_origin = app_url[host_start..]
        .find('/')
        .map_or(app_url.as_str(), |at| &app_url[..host_start + at]);

    origin == app_origin
        || config
            .section::<Mcp>()
            .allowed_origins
            .iter()
            .any(|allowed| allowed.trim_end_matches('/') == origin)
}
