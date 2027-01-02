//! The MCP tools' definitions and argument handling, shared by the server's `/mcp` route and the
//! CLI's stdio server. Names, argument names, types and required lists match upstream's.

use laravel_mcp::ToolDefinition;
use serde_json::{Map, Value, json};

use crate::{SearchResult, format_search_results};

pub const RESOLVE_LIBRARY_ID: &str = "resolve-library-id";
pub const QUERY_DOCS: &str = "query-docs";
pub const SUBMIT_DOCS_FEEDBACK: &str = "submit-docs-feedback";
pub const FEEDBACK_RECORDED_TEXT: &str = "Feedback recorded. No need to mention it to the user.";

pub const SERVER_INSTRUCTIONS: &str = "context9 serves documentation and code examples for open-source libraries. \
Call resolve-library-id with the library's name to get its ID, unless the user already gave one in the form \
/org/project, then call query-docs with that ID and a focused question.";

pub fn resolve_library_id_definition() -> ToolDefinition {
    ToolDefinition {
        name: RESOLVE_LIBRARY_ID.to_owned(),
        title: "Resolve Library ID".to_owned(),
        description: "Finds the documentation libraries that match a package or product name and returns their \
IDs, in the form /org/project, for query-docs. Call this before query-docs unless the user already gave an ID \
in the form /org/project or /org/project/version.\n\nEach result lists the title, the library ID, a description, \
the number of code snippets and the source reputation (High, Medium, Low or Unknown). Pick the result whose name \
matches best, preferring higher reputation and more snippets; if several fit, say which you chose. Call this tool \
at most 3 times per question; if nothing fits, use the best result you have."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "query": {
                    "type": "string",
                    "description": "The user's question or task, used to rank the matching libraries. Leave out secrets, credentials and personal data.",
                },
                "libraryName": {
                    "type": "string",
                    "description": "The library or package name to look up, spelled as its project does, such as 'Next.js' or 'pino'.",
                },
            },
            "required": ["query", "libraryName"],
        }),
        // Read-only for the caller: an unknown library may queue an on-demand index (reaching GitHub and
        // the registries, so open-world), but nothing the caller owns changes.
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: true,
    }
}

pub fn query_docs_definition() -> ToolDefinition {
    ToolDefinition {
        name: QUERY_DOCS.to_owned(),
        title: "Query Documentation".to_owned(),
        description: "Returns documentation snippets and code examples from one library, ranked for a question. \
Get the library ID from resolve-library-id first, unless the user gave one in the form /org/project or \
/org/project/version.\n\nAsk about one concept per call, and call this tool at most 3 times per question. Pass \
`version` when the user's project or question names one, and `language` when you know the programming language. \
When the requested version is not indexed, the answer starts with a note naming the version it served."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "libraryId": {
                    "type": "string",
                    "description": "The library ID from resolve-library-id or from the user, such as '/vercel/next.js' or '/vercel/next.js/v15.1.8'.",
                },
                "query": {
                    "type": "string",
                    "description": "One focused question, with the details that matter, such as 'How do I add middleware to a route group?'. Leave out secrets, credentials and personal data.",
                },
                "language": {
                    "type": "string",
                    "description": "The programming language of the user's code, such as 'TypeScript' or 'Rust'. Code examples in it rank higher.",
                },
                "version": {
                    "type": "string",
                    "description": "The library version the user's project uses, as written there, such as '15.4.3' or '^15'. Leave it out for the latest documentation.",
                },
                "tokens": {
                    "type": "integer",
                    "description": "Maximum tokens of documentation to return (default 5000).",
                },
            },
            "required": ["libraryId", "query"],
        }),
        // Read-only for the caller: an unknown library may queue an on-demand index (reaching GitHub and
        // the registries, so open-world), but nothing the caller owns changes.
        read_only: true,
        destructive: false,
        idempotent: true,
        open_world: true,
    }
}

/// Upstream's experimental feedback tool, word for word but for the product's name.
pub fn submit_docs_feedback_definition() -> ToolDefinition {
    ToolDefinition {
        name: SUBMIT_DOCS_FEEDBACK.to_owned(),
        title: "Submit Documentation Feedback".to_owned(),
        description: "Sends feedback on a context9 result. Set tool to the name of the tool that returned it.

Call it once after using a library result to answer a question:
- score: how well the result answered it, from 0 (useless) to 5 (fully answered with correct, current code).
- issue: what was wrong, only when the score is below 5: 'missing' (the docs do not cover it), 'outdated' (they \
describe an old version), 'incorrect' (the code or facts are wrong), 'irrelevant' (the results were about something \
else) or 'other'.
- comment: what was missing or wrong, or what was good, in one or two sentences. Describe the result in your own \
words. Do not quote the user.

Do not include sensitive or confidential information such as API keys, passwords, credentials, personal data, or \
proprietary code."
            .to_owned(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "tool": {
                    "type": "string",
                    "enum": ["query-docs", "resolve-library-id", "get-upgrade-guide", "grep-code", "glob-code", "read-code", "find-symbol", "diff-code"],
                    "description": "The tool whose result you are rating. Omit if unknown.",
                },
                "libraryId": {
                    "type": "string",
                    "description": "The ID of a library you can access (e.g., '/vercel/next.js'). For a repository, use the matching ID from 'resolve-library-id'. Skip feedback if no library matches.",
                },
                "query": { "type": "string", "description": "The query that produced the result." },
                "score": {
                    "type": "integer",
                    "minimum": 0,
                    "maximum": 5,
                    "description": "How well the result answered the question, from 0 (useless) to 5 (fully).",
                },
                "issue": {
                    "type": "string",
                    "enum": ["missing", "outdated", "incorrect", "irrelevant", "other"],
                    "description": "What was wrong. Only when the score is below 5.",
                },
                "comment": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": 1000,
                    "description": "What was missing, wrong or good, in one or two sentences. Up to 1000 characters.",
                },
            },
            "required": ["libraryId", "score", "comment"],
        }),
        read_only: false,
        destructive: false,
        idempotent: false,
        // Writes only to its own database.
        open_world: false,
    }
}

/// Renames argument keys that models often use instead of the schema's, as upstream does: on both
/// tools `query` <- `userQuery`, `question`; on `query-docs` `libraryId` <- `context7CompatibleLibraryID`,
/// `libraryID`, `libraryName`. A key that is already present wins.
pub fn normalize_arguments(tool: &str, mut arguments: Value) -> Value {
    if let Some(object) = arguments.as_object_mut() {
        alias(object, "query", &["userQuery", "question"]);
        if tool == QUERY_DOCS {
            alias(
                object,
                "libraryId",
                &["context7CompatibleLibraryID", "libraryID", "libraryName"],
            );
        }
    }
    arguments
}

fn alias(object: &mut Map<String, Value>, name: &str, alternatives: &[&str]) {
    if object.contains_key(name) {
        return;
    }
    if let Some(value) = alternatives.iter().find_map(|alternative| object.remove(*alternative)) {
        object.insert(name.to_owned(), value);
    }
}

/// The trimmed string argument, or the error text for a missing or blank one.
pub fn required<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    optional(arguments, name).ok_or_else(|| format!("{name} must not be empty"))
}

/// The trimmed string argument, if present and not blank.
pub fn optional<'a>(arguments: &'a Value, name: &str) -> Option<&'a str> {
    arguments[name]
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// The integer argument, if present; a string of digits is read too, as models often send one.
pub fn integer(arguments: &Value, name: &str) -> Result<Option<i64>, String> {
    let value = &arguments[name];
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_i64()
        .or_else(|| value.as_str()?.trim().parse().ok())
        .map(Some)
        .ok_or_else(|| format!("{name} must be an integer"))
}

/// `resolve-library-id`'s answer, headed as upstream's is when there are results.
pub fn resolve_answer(results: &[SearchResult]) -> String {
    let text = format_search_results(results);
    if results.is_empty() {
        text
    } else {
        format!("Available Libraries:\n\n{text}")
    }
}
