//! A one-tool MCP server on stdio: `printf '{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n' | cargo run -p laravel-mcp --example echo`

use laravel_mcp::{Server, Tool, ToolDefinition, ToolResult, serve_stdio};
use serde_json::{Value, json};

struct Echo;

#[async_trait::async_trait]
impl Tool for Echo {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "echo".into(),
            title: "Echo".into(),
            description: "Returns its text.".into(),
            input_schema: json!({ "type": "object", "properties": { "text": { "type": "string" } }, "required": ["text"] }),
            read_only: true,
            open_world: false,
        }
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        ToolResult::ok(arguments["text"].as_str().unwrap_or_default())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    serve_stdio(&Server::new("echo", env!("CARGO_PKG_VERSION")).tool(Echo)).await
}
