use context9_core::{LibraryId, format_context};
use laravel::prelude::*;
use laravel_ai::Embedder;
use serde_json::{Value, json};

use super::{ApiError, required};
use crate::retrieval::{self, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};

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
pub async fn show(Query(params): Query<ContextParams>, embedder: Inject<Embedder>) -> laravel::Result<Response> {
    let library_id: LibraryId = required("libraryId", params.library_id.as_deref())?
        .parse()
        .map_err(ApiError::from)?;
    let request = ContextRequest {
        library_id,
        query: required("query", params.query.as_deref())?.to_owned(),
        language: params.language,
        version: params.version,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, &embedder, DEFAULT_TOKEN_BUDGET).await?
    else {
        return Err(ApiError::NotFound.into());
    };
    if params.format.as_deref() == Some("json") {
        return Ok(Json(context_json(&request.library_id.slug(), &answer)).into_response());
    }
    Ok(format_context(&answer.snippets, answer.note.as_deref()).into_response())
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
        match &snippet.code {
            Some(code) => code_snippets.push(json!({
                "codeTitle": snippet.title,
                "codeDescription": snippet.description,
                "codeLanguage": snippet.language.as_deref().unwrap_or_default(),
                "codeTokens": snippet.token_count,
                "codeId": snippet.source_url,
                "pageTitle": snippet.page_title.as_deref().unwrap_or_default(),
                "codeList": [{ "language": snippet.language.as_deref().unwrap_or_default(), "code": code }],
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
        let status = if answer.note.is_some() { "fallback" } else { "verified" };
        body["version"] =
            json!({ "libraryId": slug, "requested": requested, "served": answer.served, "status": status });
    }
    body
}
