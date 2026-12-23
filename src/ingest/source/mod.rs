//! Fetching a library's documentation, one module per `LibraryKind`.

mod llms;
mod openapi;
pub mod pages;

use std::path::PathBuf;

use context9_parser::Format;
use laravel::workflow;

use crate::ingest::git::{self, Checkout};
use crate::ingest::repo_config::RepoConfig;
use crate::models::{Library, LibraryKind, LibraryVersion};

/// A file to index from a fetch's scratch directory.
#[derive(Debug)]
pub struct DocFile {
    /// Relative to the checkout, `/`-separated.
    pub path: String,
    pub abs: PathBuf,
    pub bytes: u64,
    pub format: Format,
    /// The page the snippets link to; `None` links to the file in the repository.
    pub url: Option<String>,
}

/// What a source fetched: the files to index, in a scratch directory removed on drop, and the
/// library metadata the source knows. `None` leaves the library's value as it is.
#[derive(Debug)]
pub struct Fetch {
    /// `commit_sha` is the git commit, or a digest of the fetched content.
    pub checkout: Checkout,
    pub files: Vec<DocFile>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    /// The owner's config, for sources that have one; saved to `libraries.config`.
    pub config: Option<RepoConfig>,
    pub warnings: Vec<String>,
}

pub async fn fetch(library: &Library, version: &LibraryVersion) -> laravel::Result<Fetch> {
    match library.kind {
        LibraryKind::Git => git::fetch_git(library, version).await,
        LibraryKind::Llmstxt => llms::fetch_llms(library).await,
        LibraryKind::Openapi => openapi::fetch_openapi(library).await,
        kind => Err(workflow::fatal(laravel::Error::msg(format!(
            "{} sources are not supported yet",
            kind.as_str()
        )))),
    }
}
