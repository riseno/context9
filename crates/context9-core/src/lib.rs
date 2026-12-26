//! The API's wire types, library IDs and the text the API and MCP tools return. No I/O.

mod dto;
mod format;
mod library_id;
pub mod tools;
pub mod version;

pub use dto::{ContextSnippet, SearchResponse, SearchResult};
pub use format::{NOT_FOUND_TEXT, SNIPPET_SEPARATOR, format_context, format_search_results, reputation};
pub use library_id::{LibraryId, LibraryIdError};
