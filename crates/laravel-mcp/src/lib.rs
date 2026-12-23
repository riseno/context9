//! A Model Context Protocol server: a tool registry, JSON-RPC dispatch shaped for an HTTP handler,
//! and a stdio runner. No framework dependency.

mod server;
mod stdio;

pub use server::{Headers, LEGACY, MODERN, Reply, SUPPORTED, Server, Tool, ToolDefinition, ToolResult};
pub use stdio::{serve_lines, serve_stdio};
