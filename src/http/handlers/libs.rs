use context9_core::SearchResponse;
use laravel::prelude::*;

use super::required;
use crate::retrieval::{self, DEFAULT_SEARCH_LIMIT};

#[laravel::query]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    query: Option<String>,
    library_name: Option<String>,
}

/// `GET /api/v2/libs/search?libraryName&query`
pub async fn search(Query(params): Query<SearchParams>) -> laravel::Result<Json<SearchResponse>> {
    let query = required("query", params.query.as_deref())?;
    let library_name = required("libraryName", params.library_name.as_deref())?;
    let results = retrieval::resolve_libraries(library_name, query, DEFAULT_SEARCH_LIMIT).await?;
    Ok(Json(SearchResponse {
        results,
        search_filter_applied: false,
    }))
}
