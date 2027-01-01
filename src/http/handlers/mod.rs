pub mod account;
pub mod admin;
pub mod auth;
pub mod context;
pub mod feedback;
pub mod keys;
pub mod libraries;
pub mod libs;
pub mod mcp;
pub mod ops;
pub mod pages;
pub mod refresh;
pub mod reports;
pub mod repos;
pub mod submissions;
pub mod webhooks;

use context9_core::{LibraryIdError, NOT_FOUND_TEXT};
use laravel::errors::Status;
use laravel::inertia;
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::ingest::Ingest;
use crate::config::ondemand::OnDemand;
use crate::ondemand::status;
use crate::retrieval::cache::Cached;

pub const RATE_LIMITED_TEXT: &str = "Too many requests. Wait the Retry-After seconds, then try again.";
pub const BUSY_TEXT: &str =
    "The server is busy. Wait the Retry-After seconds, then try again; calls with an API key are turned away last.";
pub const QUERY_TIMEOUT_TEXT: &str =
    "The query took too long and was stopped. Ask something more specific, or try again later.";
pub const KEY_REQUIRED_TEXT: &str =
    "This route needs an API key: make one on your account page and send it as Authorization: Bearer ctx9sk-….";
/// No shared cache keeps the page and the browser asks again before each reuse: every web
/// response sets the session and XSRF cookies, so a kept copy would hide a notice or a login, and a
/// library page must not outlive a takedown or a re-index.
pub const PRIVATE_NO_CACHE: &str = "private, no-cache";
/// A cached API answer is the client's to keep for 5 minutes, and no shared cache's: Laravel
/// Cloud's edge honours this header, and a takedown or a re-index could not reach its copy.
const PRIVATE_SHORT: &str = "private, max-age=300";

/// An `/api/v2` error, rendered as `{"error": code, "message": text}` (see `src/app.rs`).
#[derive(Debug, thiserror::Error, Status)]
pub enum ApiError {
    #[error("{0} must not be empty")]
    #[status(400)]
    Blank(&'static str),
    #[error(transparent)]
    #[status(400)]
    InvalidLibraryId(#[from] LibraryIdError),
    #[error("{}", NOT_FOUND_TEXT)]
    #[status(404)]
    NotFound,
    #[error("Not found.")]
    #[status(404)]
    Disabled,
    #[error("A valid admin token is required.")]
    #[status(401)]
    Unauthorized,
    #[error("{0}")]
    #[status(400)]
    InvalidRequest(&'static str),
    #[error("{0}")]
    #[status(409)]
    Conflict(String),
    #[error("That version of the library is not indexed.")]
    #[status(404)]
    VersionNotFound,
    #[error("A valid signature is required.")]
    #[status(401)]
    BadSignature,
    #[error("This API key is unknown or revoked. Send no key to call anonymously.")]
    #[status(401)]
    UnknownKey,
    /// An unknown library that cannot be indexed on demand, and why.
    #[error("{0}")]
    #[status(404)]
    Rejected(String),
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Blank(_) => "validation_error",
            Self::InvalidLibraryId(_) => "invalid_library_id",
            Self::NotFound | Self::Rejected(_) => "library_not_found",
            Self::Disabled => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::InvalidRequest(_) => "invalid_request",
            Self::Conflict(_) => "conflict",
            Self::VersionNotFound => "version_not_found",
            Self::BadSignature | Self::UnknownKey => "unauthorized",
        }
    }
}

pub fn error_body(code: &str, message: &str) -> Json<Value> {
    Json(json!({ "error": code, "message": message }))
}

/// The JSON 404 for unknown API, MCP and `/.well-known/` paths.
pub async fn not_found() -> Response {
    error_body(
        "not_found",
        "Endpoint not found. Use /mcp for MCP protocol communication.",
    )
    .with_status(404)
}

/// The fallback outside `/api`: the error page, except for MCP paths and `/.well-known/`, where MCP
/// clients take the JSON 404 as "no OAuth".
pub async fn web_not_found(request: Request) -> laravel::Result<Response> {
    let path = request.path();
    if path == "/mcp" || path.starts_with("/mcp/") || path.starts_with("/.well-known/") {
        return Ok(not_found().await);
    }
    Err(laravel::abort(404))
}

/// Back to the page the form was on, with `text` as its notice.
fn notice(text: impl Into<String>) -> laravel::Result<Response> {
    inertia::flash("status", text.into())?;
    Ok(Redirect::back().into_response())
}

/// `answer` with its ETag, or a 304 without its body when the client holds it (`If-None-Match`).
fn with_etag(answer: Cached, request: &Request) -> Response {
    let held = request.header("if-none-match").is_some_and(|tags| {
        tags.split(',')
            .map(str::trim)
            .any(|tag| tag == "*" || tag.trim_start_matches("W/") == answer.etag)
    });
    let etag = answer.etag.clone();
    let response = match held {
        true => StatusCode::NOT_MODIFIED.into_response(),
        false => sent(answer),
    };
    response
        .with_header("etag", etag)
        .with_header("cache-control", PRIVATE_SHORT)
}

/// `answer`'s body alone, for an answer nobody may keep.
fn sent(answer: Cached) -> Response {
    answer
        .body
        .into_response()
        .with_header("content-type", answer.content_type)
}

/// The 429 the API's throttle answers, for the on-demand quota.
fn rate_limited(retry_after_seconds: u64) -> Response {
    error_body("rate_limited", RATE_LIMITED_TEXT)
        .with_status(429)
        .with_header("retry-after", retry_after_seconds.to_string())
}

/// Said for a library that is served, when its query had no vector (shed, or the embedding failed)
/// and full text found nothing.
pub const SHED_BUSY_TEXT: &str =
    "The server is too busy to search this library's documentation right now. Try again shortly.";
const SHED_RETRY_SECONDS: u64 = 5;

/// A 503 for [`SHED_BUSY_TEXT`], to ask again in a few seconds.
fn shed_busy() -> Response {
    error_body("busy", SHED_BUSY_TEXT)
        .with_status(503)
        .with_header("retry-after", SHED_RETRY_SECONDS.to_string())
}

/// A 503 for a lookup the pending cap stopped, saying when to try again.
fn busy() -> Response {
    let wait = OnDemand::current().eta_seconds;
    error_body("busy", &status::limited_text(wait))
        .with_status(503)
        .with_header("retry-after", wait.to_string())
}

/// Lets through the operator holding `INGEST_ADMIN_TOKEN`; the route is off while it is unset.
fn operator(request: &Request) -> Result<(), ApiError> {
    let token = Ingest::current().admin_token;
    if token.is_empty() {
        return Err(ApiError::Disabled);
    }
    // Digests of equal length, so the comparison says nothing about the token's length.
    let given = request.bearer_token().unwrap_or_default();
    match Sha256::digest(given) == Sha256::digest(&token) {
        true => Ok(()),
        false => Err(ApiError::Unauthorized),
    }
}

/// The trimmed parameter, or a `Blank` error when it is missing or blank.
fn required<'a>(name: &'static str, value: Option<&'a str>) -> Result<&'a str, ApiError> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(ApiError::Blank(name))
}
