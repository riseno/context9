pub mod context;
pub mod libs;
pub mod mcp;
pub mod repos;
pub mod welcome;

use context9_core::{LibraryIdError, NOT_FOUND_TEXT};
use laravel::errors::Status;
use laravel::prelude::*;
use serde_json::{Value, json};

pub const RATE_LIMITED_TEXT: &str = "Too many requests. Wait the Retry-After seconds, then try again.";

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
}

impl ApiError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Blank(_) => "validation_error",
            Self::InvalidLibraryId(_) => "invalid_library_id",
            Self::NotFound => "library_not_found",
            Self::Disabled => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::InvalidRequest(_) => "invalid_request",
            Self::Conflict(_) => "conflict",
        }
    }
}

pub fn error_body(code: &str, message: &str) -> Json<Value> {
    Json(json!({ "error": code, "message": message }))
}

/// The trimmed parameter, or a `Blank` error when it is missing or blank.
fn required<'a>(name: &'static str, value: Option<&'a str>) -> Result<&'a str, ApiError> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or(ApiError::Blank(name))
}
