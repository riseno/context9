use serde_json::{Value, json};

/// The stateless revision: every request names its version in `_meta`, and HTTP headers repeat it.
pub const MODERN: &str = "2026-07-28";
/// Revisions negotiated once by `initialize`, newest first.
pub const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const SUPPORTED: [&str; 4] = [MODERN, LEGACY[0], LEGACY[1], LEGACY[2]];

// Discovery and the tool list change only on deploy, so any cache may share them for five minutes.
const CACHE_TTL_MS: u64 = 300_000;

pub struct ToolDefinition {
    pub name: String,
    pub title: String,
    pub description: String,
    pub input_schema: Value,
    pub read_only: bool,
    /// The tool may delete or overwrite what already exists.
    pub destructive: bool,
    /// Calling it again with the same arguments changes nothing more.
    pub idempotent: bool,
    /// The tool reaches outside the server's own data, like a web search.
    pub open_world: bool,
}

pub struct ToolResult {
    pub text: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    /// A failure the model should read, such as bad arguments; not a protocol error.
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

#[async_trait::async_trait]
pub trait Tool: Send + Sync {
    fn definition(&self) -> ToolDefinition;
    async fn call(&self, arguments: Value) -> ToolResult;
    /// Whether the tool is offered now: one that is not is neither listed nor called.
    fn listed(&self) -> bool {
        true
    }
}

/// The Streamable HTTP headers that must agree with a modern request's body.
#[derive(Clone, Copy, Default)]
pub struct Headers<'a> {
    pub protocol_version: Option<&'a str>,
    pub method: Option<&'a str>,
    pub name: Option<&'a str>,
}

/// An HTTP status and the JSON-RPC response to send, if any.
pub struct Reply {
    pub status: u16,
    pub body: Option<Value>,
}

pub struct Server {
    name: String,
    version: String,
    instructions: Option<String>,
    tools: Vec<(ToolDefinition, Box<dyn Tool>)>,
}

impl Server {
    pub fn new(name: &str, version: &str) -> Self {
        Self {
            name: name.to_owned(),
            version: version.to_owned(),
            instructions: None,
            tools: Vec::new(),
        }
    }

    pub fn instructions(mut self, text: &str) -> Self {
        self.instructions = Some(text.to_owned());
        self
    }

    pub fn tool(mut self, tool: impl Tool + 'static) -> Self {
        self.tools.push((tool.definition(), Box::new(tool)));
        self
    }

    /// Answers one JSON-RPC message received over HTTP.
    pub async fn handle(&self, body: &str, headers: &Headers<'_>) -> Reply {
        self.dispatch(body, Some(headers)).await
    }

    /// `headers` is `None` on stdio, which has no HTTP headers to check.
    pub(crate) async fn dispatch(&self, body: &str, headers: Option<&Headers<'_>>) -> Reply {
        let Ok(message) = serde_json::from_str::<Value>(body) else {
            return reply(400, error(None, -32700, "Parse error", None));
        };
        let method = message
            .as_object()
            .filter(|message| message.get("jsonrpc").and_then(Value::as_str) == Some("2.0"))
            .and_then(|message| message.get("method")?.as_str());
        let Some(method) = method else {
            return reply(400, error(None, -32600, "Invalid request", None));
        };
        let Some(id) = message.get("id").cloned() else {
            return Reply {
                status: 202,
                body: None,
            };
        };
        let params = message.get("params").unwrap_or(&Value::Null);

        let unknown_method_status =
            if let Some(version) = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str() {
                if headers.is_some_and(|headers| headers.protocol_version != Some(version)) {
                    return mismatch(id, "MCP-Protocol-Version");
                }
                if version != MODERN {
                    return unsupported(id, version);
                }
                if let Some(headers) = headers {
                    if headers.method != Some(method) {
                        return mismatch(id, "Mcp-Method");
                    }
                    if method == "tools/call" && (headers.name.is_none() || headers.name != params["name"].as_str()) {
                        return mismatch(id, "Mcp-Name");
                    }
                }
                404
            } else {
                if method == "initialize" {
                    return reply(200, self.complete(id, self.initialize(params)));
                }
                match headers
                    .and_then(|headers| headers.protocol_version)
                    .unwrap_or("2025-03-26")
                {
                    MODERN => return mismatch(id, "MCP-Protocol-Version"),
                    version if !LEGACY.contains(&version) => return unsupported(id, version),
                    _ => {}
                }
                200
            };

        let result = match method {
            "server/discover" => {
                let mut result = json!({
                    "supportedVersions": SUPPORTED,
                    "capabilities": { "tools": {} },
                    "ttlMs": CACHE_TTL_MS,
                    "cacheScope": "public",
                });
                if let Some(instructions) = &self.instructions {
                    result["instructions"] = json!(instructions);
                }
                result
            }
            "tools/list" => json!({ "tools": self.definitions(), "ttlMs": CACHE_TTL_MS, "cacheScope": "public" }),
            "ping" => json!({}),
            "tools/call" => {
                let Some(name) = params["name"].as_str() else {
                    return reply(200, error(Some(id), -32602, "Missing tool name", None));
                };
                let found = self
                    .tools
                    .iter()
                    .find(|(definition, tool)| definition.name == name && tool.listed());
                let Some((_, tool)) = found else {
                    return reply(200, error(Some(id), -32602, &format!("Unknown tool: {name}"), None));
                };
                let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let result = tool.call(arguments).await;
                json!({ "content": [{ "type": "text", "text": result.text }], "isError": result.is_error })
            }
            _ => {
                let message = format!("Method not found: {method}");
                return reply(unknown_method_status, error(Some(id), -32601, &message, None));
            }
        };

        reply(200, self.complete(id, result))
    }

    fn definitions(&self) -> Vec<Value> {
        self.tools
            .iter()
            .filter(|(_, tool)| tool.listed())
            .map(|(definition, _)| {
                json!({
                    "name": definition.name,
                    "title": definition.title,
                    "description": definition.description,
                    "inputSchema": definition.input_schema,
                    "annotations": {
                        "readOnlyHint": definition.read_only,
                        "destructiveHint": definition.destructive,
                        "idempotentHint": definition.idempotent,
                        "openWorldHint": definition.open_world,
                    },
                })
            })
            .collect()
    }

    fn server_info(&self) -> Value {
        json!({ "name": self.name, "version": self.version })
    }

    fn initialize(&self, params: &Value) -> Value {
        let version = params["protocolVersion"]
            .as_str()
            .filter(|version| LEGACY.contains(version))
            .unwrap_or(LEGACY[0]);
        let mut result = json!({
            "protocolVersion": version,
            "capabilities": { "tools": {} },
            "serverInfo": self.server_info(),
        });
        if let Some(instructions) = &self.instructions {
            result["instructions"] = json!(instructions);
        }
        result
    }

    fn complete(&self, id: Value, mut result: Value) -> Value {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ "io.modelcontextprotocol/serverInfo": self.server_info() });
        json!({ "jsonrpc": "2.0", "id": id, "result": result })
    }
}

/// A JSON-RPC error response; `id` is `None` when the request's id is unknown.
pub fn error(id: Option<Value>, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = json!({ "code": code, "message": message });
    if let Some(data) = data {
        error["data"] = data;
    }
    let mut response = json!({ "jsonrpc": "2.0", "error": error });
    if let Some(id) = id {
        response["id"] = id;
    }
    response
}

fn mismatch(id: Value, header: &str) -> Reply {
    reply(
        400,
        error(Some(id), -32020, &format!("Header mismatch: {header}"), None),
    )
}

fn unsupported(id: Value, requested: &str) -> Reply {
    let data = json!({ "supported": SUPPORTED, "requested": requested });
    reply(400, error(Some(id), -32022, "Unsupported protocol version", Some(data)))
}

fn reply(status: u16, body: Value) -> Reply {
    Reply {
        status,
        body: Some(body),
    }
}
