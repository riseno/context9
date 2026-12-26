//! Library resolution and hybrid snippet retrieval, shared by the API and the MCP tools.

pub mod cache;
mod pack;
pub mod rank;
mod resolve;
mod search;
pub mod shed;
pub mod trust;

pub use pack::pack;
pub use resolve::{
    DEFAULT_SEARCH_LIMIT, Filter, LibraryPage, Listing, Selected, library_page, resolve_libraries,
    resolve_with_on_demand, select_libraries,
};
pub use search::{
    Answer, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET, Degraded, MAX_TOKEN_BUDGET,
    MIN_TOKEN_BUDGET, VersionStatus, clamp_budget, query_context, query_context_tuned, query_or_request,
    served_library,
};
