//! Library resolution and hybrid snippet retrieval, shared by the API and the MCP tools.

mod pack;
pub mod rank;
pub mod rerank;
mod resolve;
mod search;
pub mod trust;

pub use pack::pack;
pub use resolve::{DEFAULT_SEARCH_LIMIT, resolve_libraries, resolve_with_on_demand};
pub use search::{
    Answer, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET, VersionStatus, query_context,
    query_context_tuned, query_or_request, served_library,
};
