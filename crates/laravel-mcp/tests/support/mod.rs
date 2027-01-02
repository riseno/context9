#![allow(dead_code, reason = "each test file uses some of these")]

use laravel_mcp::{Server, Tool, ToolDefinition, ToolResult};
use serde_json::{Value, json};

pub struct Echo;

#[async_trait::async_trait]
impl Tool for Echo {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "echo".into(),
            title: "Echo".into(),
            description: "Returns its text.".into(),
            input_schema: json!({
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"],
            }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        }
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        ToolResult::ok(arguments["text"].as_str().unwrap_or_default())
    }
}

pub struct Fails;

#[async_trait::async_trait]
impl Tool for Fails {
    fn definition(&self) -> ToolDefinition {
        ToolDefinition {
            name: "fails".into(),
            title: "Fails".into(),
            description: "Always fails.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
            read_only: false,
            destructive: false,
            idempotent: false,
            open_world: true,
        }
    }

    async fn call(&self, _arguments: Value) -> ToolResult {
        ToolResult::error("it broke")
    }
}

pub fn server() -> Server {
    Server::new("demo", "1.2.3")
        .instructions("Use echo.")
        .tool(Echo)
        .tool(Fails)
}
