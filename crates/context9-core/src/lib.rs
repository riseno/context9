//! The API's wire types, library IDs and the text the API and MCP tools return. No I/O.

mod dto;
mod format;
mod library_id;
pub mod tools;

pub use dto::{ContextSnippet, SearchResponse, SearchResult};
pub use format::{NO_LIBRARIES_TEXT, NOT_FOUND_TEXT, format_context, format_search_results};
pub use library_id::{LibraryId, LibraryIdError};
