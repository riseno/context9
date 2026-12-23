use context9_core::{LibraryId, format_context};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::{ApiError, busy, rate_limited, required};
use crate::ondemand::{Lookup, status};
use crate::retrieval::{self, Answer, ContextAnswer, ContextRequest, DEFAULT_TOKEN_BUDGET, VersionStatus};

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
}

/// `GET /api/v2/context?libraryId&query[&language][&version][&type=txt|json]`
pub async fn show(Query(params): Query<ContextParams>) -> laravel::Result<Response> {
    let library_id: LibraryId = required("libraryId", params.library_id.as_deref())?
        .parse()
        .map_err(ApiError::from)?;
    let request = ContextRequest {
        library_id,
        query: required("query", params.query.as_deref())?.to_owned(),
        language: params.language,
        version: params.version,
    };
    let json = params.format.as_deref() == Some("json");
    let answer = match retrieval::query_or_request(&request, DEFAULT_TOKEN_BUDGET).await? {
        Answer::Context(answer) => answer,
        Answer::Unavailable(lookup) => return unavailable(&lookup, json),
    };
    if json {
        return Ok(Json(context_json(&request.library_id.slug(), &answer)).into_response());
    }
    Ok(format_context(&answer.snippets, answer.note.as_deref()).into_response())
}

/// A library being indexed, or whose first run failed and will be retried, is a 202 saying when
/// to ask again (upstream's client shows a 202's body as a normal answer); a full queue a 503 with
/// the same; the rest are errors.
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

/// Upstream's JSON shape: code and info snippets in separate lists, `rank` across both.
fn context_json(slug: &str, answer: &ContextAnswer) -> Value {
    let generation_date = answer
        .indexed_at
        .map(|at| at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default();
    let (mut code_snippets, mut info_snippets) = (Vec::new(), Vec::new());
    for (index, snippet) in answer.snippets.iter().enumerate() {
        let rank = index + 1;
        let language = snippet.language.as_deref().unwrap_or_default();
        match &snippet.code {
            Some(code) => code_snippets.push(json!({
                "codeTitle": snippet.title,
                "codeDescription": snippet.description,
                "codeLanguage": language,
                "codeTokens": snippet.token_count,
                "codeId": snippet.source_url,
                "pageTitle": snippet.page_title.as_deref().unwrap_or_default(),
                "codeList": [{ "language": language, "code": code }],
                "generationDate": generation_date,
                "isDynamic": false,
                "sourceFile": snippet.source_file,
                "rank": rank,
            })),
            None => info_snippets.push(json!({
                "pageId": snippet.source_url,
                "breadcrumb": snippet.title,
                "content": snippet.content,
                "contentTokens": snippet.token_count,
                "rank": rank,
            })),
        }
    }
    let mut body = json!({ "libraryId": slug, "codeSnippets": code_snippets, "infoSnippets": info_snippets });
    if let Some(requested) = &answer.requested {
        let status = match answer.status {
            VersionStatus::Verified => "verified",
            VersionStatus::Resolved => "resolved",
            VersionStatus::Fallback => "fallback",
        };
        body["version"] =
            json!({ "libraryId": slug, "requested": requested, "served": answer.served, "status": status });
    }
    body
}
