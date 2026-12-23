use context9_core::SearchResponse;
use laravel::prelude::*;

use super::{rate_limited, required};
use crate::ondemand::Lookup;
use crate::retrieval::{self, DEFAULT_SEARCH_LIMIT};

#[laravel::query]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    query: Option<String>,
    library_name: Option<String>,
}

/// `GET /api/v2/libs/search?libraryName&query`
pub async fn search(Query(params): Query<SearchParams>) -> laravel::Result<Response> {
    let query = required("query", params.query.as_deref())?;
    let library_name = required("libraryName", params.library_name.as_deref())?;
    let (results, lookup) = retrieval::resolve_with_on_demand(library_name, query, DEFAULT_SEARCH_LIMIT).await?;
    if let Lookup::Throttled { retry_after_seconds } = lookup
        && results.is_empty()
    {
        return Ok(rate_limited(retry_after_seconds));
    }
    Ok(Json(SearchResponse {
        results,
        search_filter_applied: false,
    })
    .into_response())
}
