use context9_core::LibraryId;
use laravel::prelude::*;
use serde_json::json;

use super::{ApiError, busy, rate_limited, required, sent, shed_busy, with_etag};
use crate::observability::metrics::Phases;
use crate::ondemand::{Lookup, status};
use crate::retrieval::cache::Kind;
use crate::retrieval::{self, Answer, ContextRequest};

#[laravel::query]
#[serde(rename_all = "camelCase")]
pub struct ContextParams {
    library_id: Option<String>,
    query: Option<String>,
    language: Option<String>,
    version: Option<String>,
    /// `txt` (the default) or `json`.
    #[serde(rename = "type")]
    format: Option<String>,
    /// The most tokens the answer may hold, see `retrieval::clamp_budget`.
    tokens: Option<String>,
}

/// `GET /api/v2/context?libraryId&query[&language][&version][&type=txt|json][&tokens]`, from the response
/// cache when the served version answered the same before.
/// `Server-Timing` says how long each phase of it took.
pub async fn show(Query(params): Query<ContextParams>, http: Request) -> laravel::Result<Response> {
    let mut phases = Phases::start();
    let library_id: LibraryId = required("libraryId", params.library_id.as_deref())?
        .parse()
        .map_err(ApiError::from)?;
    let request = ContextRequest {
        library_id,
        query: required("query", params.query.as_deref())?.to_owned(),
        language: params.language,
        version: params.version,
    };
    let tokens = params
        .tokens
        .as_deref()
        .map(str::trim)
        .filter(|tokens| !tokens.is_empty())
        .map(str::parse)
        .transpose()
        .map_err(|_| ApiError::InvalidRequest("tokens must be an integer"))?;
    let json = params.format.as_deref() == Some("json");
    let kind = if json { Kind::Json } else { Kind::Text };
    let budget = retrieval::clamp_budget(tokens);
    let response = match retrieval::query_or_request(&request, kind, budget, &mut phases).await? {
        Answer::Context {
            answer,
            degraded: false,
        } => with_etag(answer, &http),
        Answer::Context { answer, degraded: true } => sent(answer),
        Answer::Unavailable(lookup) => unavailable(&lookup, json)?,
        Answer::Busy => shed_busy(),
    };
    Ok(response.with_header("server-timing", phases.server_timing()))
}

/// A library being indexed, or whose first run failed and will be retried, is a 202 saying when
/// to ask again (upstream's client shows a 202's body as a normal answer); a full queue a 503 with
/// the same; the rest are errors. None of them is cached.
fn unavailable(lookup: &Lookup, json: bool) -> laravel::Result<Response> {
    let (state, slug, wait, message) = match lookup {
        Lookup::Pending { slug, eta_seconds } => {
            ("indexing", slug, *eta_seconds, status::pending_text(slug, *eta_seconds))
        }
        Lookup::Failed {
            slug,
            reason,
            retry_in_seconds,
        } => (
            "error",
            slug,
            *retry_in_seconds,
            status::failed_text(slug, reason, *retry_in_seconds),
        ),
        Lookup::Rejected { slug, reason } => return Err(ApiError::Rejected(status::rejected_text(slug, reason)).into()),
        Lookup::Throttled { retry_after_seconds } => return Ok(rate_limited(*retry_after_seconds)),
        Lookup::Busy => return Ok(busy()),
        _ => return Err(ApiError::NotFound.into()),
    };
    let response = match json {
        true => {
            Json(json!({ "state": state, "libraryId": slug, "retryAfter": wait, "message": message })).into_response()
        }
        false => message.into_response(),
    };
    Ok(response.with_status(202).with_header("retry-after", wait.to_string()))
}
