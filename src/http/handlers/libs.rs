use context9_core::SearchResponse;
use laravel::prelude::*;

use super::{busy, rate_limited, required, with_etag};
use crate::ondemand::Lookup;
use crate::retrieval::cache::{self, Cached};
use crate::retrieval::{self, DEFAULT_SEARCH_LIMIT};

#[laravel::query]
#[serde(rename_all = "camelCase")]
pub struct SearchParams {
    query: Option<String>,
    library_name: Option<String>,
}

/// `GET /api/v2/libs/search?libraryName&query`: from the response cache for a minute while no
/// library changes.
pub async fn search(Query(params): Query<SearchParams>, http: Request) -> laravel::Result<Response> {
    let query = required("query", params.query.as_deref())?;
    let library_name = required("libraryName", params.library_name.as_deref())?;
    let key = cache::search_key(library_name, query).await?;
    if let Some(hit) = cache::lookup(&key).await? {
        return Ok(with_etag(hit, &http));
    }
    let (results, lookup) = retrieval::resolve_with_on_demand(library_name, query, DEFAULT_SEARCH_LIMIT).await?;
    if results.is_empty() {
        match lookup {
            Lookup::Throttled { retry_after_seconds } => return Ok(rate_limited(retry_after_seconds)),
            Lookup::Busy => return Ok(busy()),
            _ => {}
        }
    }
    let answer = SearchResponse {
        results,
        search_filter_applied: false,
    };
    // An on-demand lookup took part: its answer changes as the lookup runs.
    if lookup != Lookup::Disabled {
        return Ok(Json(answer).into_response());
    }
    let answer = Cached::json(&answer)?;
    cache::store(&key, &answer, cache::SEARCH_TTL).await;
    Ok(with_etag(answer, &http))
}
