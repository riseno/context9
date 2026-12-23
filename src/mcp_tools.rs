//! `resolve-library-id` and `query-docs` over the retrieval service, served at `POST /mcp`.

use std::sync::OnceLock;

use context9_core::tools::{
    self, QUERY_DOCS, RESOLVE_LIBRARY_ID, SERVER_INSTRUCTIONS, normalize_arguments, optional, required,
};
use context9_core::{LibraryId, LibraryIdError, NOT_FOUND_TEXT, format_context};
use laravel_ai::Embedder;
use laravel_mcp::{Server, Tool, ToolDefinition, ToolResult};
use serde_json::Value;

use crate::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_SEARCH_LIMIT, DEFAULT_TOKEN_BUDGET};

/// The MCP server; its tools resolve services from the running application on each call.
pub fn server() -> &'static Server {
    static SERVER: OnceLock<Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        Server::new("context9", env!("CARGO_PKG_VERSION"))
            .instructions(SERVER_INSTRUCTIONS)
            .tool(ResolveLibraryId)
            .tool(QueryDocs)
    })
}

struct ResolveLibraryId;

#[async_trait::async_trait]
impl Tool for ResolveLibraryId {
    fn definition(&self) -> ToolDefinition {
        tools::resolve_library_id_definition()
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        resolve(normalize_arguments(RESOLVE_LIBRARY_ID, arguments))
            .await
            .unwrap_or_else(ToolResult::error)
    }
}

async fn resolve(arguments: Value) -> Result<ToolResult, String> {
    let query = required(&arguments, "query")?;
    let library_name = required(&arguments, "libraryName")?;
    let results = retrieval::resolve_libraries(library_name, query, DEFAULT_SEARCH_LIMIT)
        .await
        .map_err(failed)?;
    Ok(ToolResult::ok(tools::resolve_answer(&results)))
}

struct QueryDocs;

#[async_trait::async_trait]
impl Tool for QueryDocs {
    fn definition(&self) -> ToolDefinition {
        tools::query_docs_definition()
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        query_docs(normalize_arguments(QUERY_DOCS, arguments))
            .await
            .unwrap_or_else(ToolResult::error)
    }
}

async fn query_docs(arguments: Value) -> Result<ToolResult, String> {
    let library_id: LibraryId = required(&arguments, "libraryId")?
        .parse()
        .map_err(|error: LibraryIdError| error.to_string())?;
    let request = ContextRequest {
        library_id,
        query: required(&arguments, "query")?.to_owned(),
        language: optional(&arguments, "language").map(str::to_owned),
        version: optional(&arguments, "version").map(str::to_owned),
    };
    let embedder = laravel::resolve::<Embedder>().await.map_err(failed)?;
    let outcome = retrieval::query_context(&request, &embedder, DEFAULT_TOKEN_BUDGET)
        .await
        .map_err(failed)?;
    match outcome {
        ContextOutcome::Found(answer) => Ok(ToolResult::ok(format_context(&answer.snippets, answer.note.as_deref()))),
        ContextOutcome::NotFound => Err(NOT_FOUND_TEXT.to_owned()),
    }
}

/// Logs the failure and returns the text the model sees, without internal details.
fn failed(error: laravel::Error) -> String {
    let message = format!("context9 could not answer: {}", laravel::errors::public_message(&error));
    laravel::report(error);
    message
}
