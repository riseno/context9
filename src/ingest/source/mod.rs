//! Fetching a library's documentation, one module per `LibraryKind`.

pub mod docs_site;
mod llms;
mod openapi;
pub mod pages;
mod website;

use std::path::PathBuf;

use context9_parser::Format;

use crate::config::ingest::Ingest;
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
    /// Further scratch directories `files` point into, such as a docs site's.
    pub attached: Vec<Checkout>,
}

/// A fetch or a stage past one of its library's caps ([`Ingest::for_library`]): asking again
/// cannot change it, so the run ends.
#[derive(Debug, thiserror::Error)]
#[error("over the limit of {0}")]
pub struct OverLimit(pub String);

/// Refuses `files` documentation files of `bytes` in all past the caps of `config`.
pub fn check_caps(config: &Ingest, files: usize, bytes: u64) -> laravel::Result<()> {
    if files > config.max_files {
        return Err(OverLimit(format!("{} documentation files", config.max_files)).into());
    }
    if bytes > config.max_total_bytes {
        return Err(OverLimit(format!("{} bytes of documentation", config.max_total_bytes)).into());
    }
    Ok(())
}

pub async fn fetch(library: &Library, version: &LibraryVersion) -> laravel::Result<Fetch> {
    match library.kind {
        LibraryKind::Git => git::fetch_git(library, version).await,
        LibraryKind::Llmstxt => llms::fetch_llms(library).await,
        LibraryKind::Openapi => openapi::fetch_openapi(library).await,
        LibraryKind::Website => website::fetch_website(library).await,
    }
}
