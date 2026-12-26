//! The two MCP tools, answered by calling a context9 API.

use std::sync::Arc;

use context9_core::tools::{self, QUERY_DOCS, RESOLVE_LIBRARY_ID, integer, normalize_arguments, optional, required};
use laravel_mcp::{Tool, ToolDefinition, ToolResult};
use serde_json::Value;

use crate::api::Api;

pub struct ResolveLibraryId(pub Arc<Api>);

#[async_trait::async_trait]
impl Tool for ResolveLibraryId {
    fn definition(&self) -> ToolDefinition {
        tools::resolve_library_id_definition()
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        let arguments = normalize_arguments(RESOLVE_LIBRARY_ID, arguments);
        let (query, library_name) = match (required(&arguments, "query"), required(&arguments, "libraryName")) {
            (Ok(query), Ok(library_name)) => (query, library_name),
            (Err(message), _) | (_, Err(message)) => return ToolResult::error(message),
        };
        match self.0.search(query, library_name).await {
            Ok(response) => ToolResult::ok(tools::resolve_answer(&response.results)),
            Err(error) => ToolResult::error(error.to_string()),
        }
    }
}

pub struct QueryDocs(pub Arc<Api>);

#[async_trait::async_trait]
impl Tool for QueryDocs {
    fn definition(&self) -> ToolDefinition {
        tools::query_docs_definition()
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        let arguments = normalize_arguments(QUERY_DOCS, arguments);
        let (library_id, query) = match (required(&arguments, "libraryId"), required(&arguments, "query")) {
            (Ok(library_id), Ok(query)) => (library_id, query),
            (Err(message), _) | (_, Err(message)) => return ToolResult::error(message),
        };
        let (language, version) = (optional(&arguments, "language"), optional(&arguments, "version"));
        let tokens = match integer(&arguments, "tokens") {
            Ok(tokens) => tokens,
            Err(message) => return ToolResult::error(message),
        };
        match self.0.context(library_id, query, language, version, tokens).await {
            Ok(text) => ToolResult::ok(text),
            Err(error) => ToolResult::error(error.to_string()),
        }
    }
}
