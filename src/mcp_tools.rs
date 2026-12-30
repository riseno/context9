//! `resolve-library-id` and `query-docs` over the retrieval service, and `submit-docs-feedback`
//! when feedback is on, served at `POST /mcp`.

use std::sync::OnceLock;

use context9_core::tools::{
    self, FEEDBACK_RECORDED_TEXT, QUERY_DOCS, RESOLVE_LIBRARY_ID, SERVER_INSTRUCTIONS, integer, normalize_arguments,
    optional, required,
};
use context9_core::{LibraryId, LibraryIdError, NOT_FOUND_TEXT};
use laravel::db::DatabaseError;
use laravel::validation::{Validate, ValidationError};
use laravel_mcp::{Server, Tool, ToolDefinition, ToolResult};
use serde_json::Value;

use crate::app::statement_cancelled;
use crate::config::feedback::Feedback;
use crate::config::ondemand::OnDemand;
use crate::http::handlers::SHED_BUSY_TEXT;
use crate::models::feedback::{self, Rating, Recorded};
use crate::observability::metrics::Phases;
use crate::ondemand::{Lookup, status};
use crate::retrieval::cache::Kind;
use crate::retrieval::{self, Answer, ContextRequest, DEFAULT_SEARCH_LIMIT};

/// What a tool says when its statements were stopped for taking too long.
const BUSY_TEXT: &str = "The library is busy; try again";

/// The MCP server; its tools resolve services from the running application on each call.
pub fn server() -> &'static Server {
    static SERVER: OnceLock<Server> = OnceLock::new();
    SERVER.get_or_init(|| {
        Server::new("context9", env!("CARGO_PKG_VERSION"))
            .instructions(SERVER_INSTRUCTIONS)
            .tool(ResolveLibraryId)
            .tool(QueryDocs)
            .tool(SubmitDocsFeedback)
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
    let wait = match lookup {
        Lookup::Throttled { retry_after_seconds } => Some(retry_after_seconds),
        Lookup::Busy => Some(OnDemand::current().eta_seconds),
        _ => None,
    };
    match wait {
        Some(seconds) if results.is_empty() => Ok(ToolResult::ok(status::limited_text(seconds))),
        _ => Ok(ToolResult::ok(tools::resolve_answer(&results))),
    }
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
    let budget = retrieval::clamp_budget(integer(&arguments, "tokens")?);
    // The text `/v2/context` sends, so the two share cached answers.
    let answer = retrieval::query_or_request(&request, Kind::Text, budget, &mut Phases::start())
        .await
        .map_err(failed)?;
    // A library on its way is an ordinary answer telling the agent to ask again, never an error.
    match answer {
        Answer::Context { answer, .. } => Ok(ToolResult::ok(answer.body)),
        Answer::Unavailable(Lookup::Pending { slug, eta_seconds }) => {
            Ok(ToolResult::ok(status::pending_text(&slug, eta_seconds)))
        }
        Answer::Unavailable(Lookup::Failed {
            slug,
            reason,
            retry_in_seconds,
        }) => Ok(ToolResult::ok(status::failed_text(&slug, &reason, retry_in_seconds))),
        Answer::Unavailable(Lookup::Throttled { retry_after_seconds }) => {
            Ok(ToolResult::ok(status::limited_text(retry_after_seconds)))
        }
        Answer::Unavailable(Lookup::Busy) => Ok(ToolResult::ok(status::limited_text(OnDemand::current().eta_seconds))),
        Answer::Unavailable(Lookup::Rejected { slug, reason }) => Err(status::rejected_text(&slug, &reason)),
        Answer::Unavailable(_) => Err(NOT_FOUND_TEXT.to_owned()),
        Answer::Busy => Ok(ToolResult::ok(SHED_BUSY_TEXT.to_owned())),
    }
}

struct SubmitDocsFeedback;

#[async_trait::async_trait]
impl Tool for SubmitDocsFeedback {
    fn definition(&self) -> ToolDefinition {
        tools::submit_docs_feedback_definition()
    }

    fn listed(&self) -> bool {
        Feedback::current().enabled
    }

    async fn call(&self, arguments: Value) -> ToolResult {
        submit_feedback(arguments).await.unwrap_or_else(ToolResult::error)
    }
}

async fn submit_feedback(arguments: Value) -> Result<ToolResult, String> {
    let rating: Rating = serde_json::from_value(arguments).map_err(|error| format!("Invalid feedback: {error}."))?;
    match rating.validate().await {
        Ok(()) => {}
        Err(ValidationError::Invalid(errors)) => {
            let messages: Vec<&str> = errors.errors().values().flatten().map(String::as_str).collect();
            return Err(messages.join(" "));
        }
        Err(ValidationError::Failed(error)) => return Err(failed(error)),
    }
    match feedback::record(rating, "mcp").await.map_err(failed)? {
        Recorded::Yes => Ok(ToolResult::ok(FEEDBACK_RECORDED_TEXT)),
        Recorded::NotFound => Err(NOT_FOUND_TEXT.to_owned()),
        Recorded::Limited { retry_after_seconds } => Err(status::limited_text(retry_after_seconds)),
    }
}

/// Logs the failure and returns the text the model sees, without internal details.
fn failed(error: laravel::Error) -> String {
    let message = match error.downcast_ref::<DatabaseError>() {
        Some(database) if statement_cancelled(database) => BUSY_TEXT.to_owned(),
        _ => format!("context9 could not answer: {}", laravel::errors::public_message(&error)),
    };
    laravel::report(error);
    message
}
