//! `resolve-library-id` and `query-docs` over the retrieval service, served at `POST /mcp`.

use std::sync::OnceLock;

use context9_core::tools::{
    self, QUERY_DOCS, RESOLVE_LIBRARY_ID, SERVER_INSTRUCTIONS, normalize_arguments, optional, required,
};
use context9_core::{LibraryId, LibraryIdError, NOT_FOUND_TEXT, format_context};
use laravel_mcp::{Server, Tool, ToolDefinition, ToolResult};
use serde_json::Value;

use crate::config::ondemand::OnDemand;
use crate::ondemand::Lookup;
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
    let (results, lookup) = retrieval::resolve_with_on_demand(library_name, query, DEFAULT_SEARCH_LIMIT)
        .await
        .map_err(failed)?;
    if results.is_empty()
        && let Some(text) = limited_text(&lookup)
    {
        return Ok(ToolResult::ok(text));
    }
    Ok(ToolResult::ok(tools::resolve_answer(&results)))
}

/// For a lookup the quota or the pending cap stopped: when to try again. Text rather than a tool
/// error, which would make an agent give up.
fn limited_text(lookup: &Lookup) -> Option<String> {
    let seconds = match lookup {
        Lookup::Throttled { retry_after_seconds } => *retry_after_seconds,
        Lookup::Busy => OnDemand::current().eta_seconds,
        _ => return None,
    };
    Some(format!(
        "New libraries are being added at a limited rate. Try this lookup again in about {} minutes.",
        seconds.div_ceil(60).max(1)
    ))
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
    let outcome = retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET)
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
