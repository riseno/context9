use laravel::model::{BelongsTo, Faker, HasMany, IntoCreate, create, factory, model};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::config::embeddings::Embeddings;
use crate::models::{Library, Snippet};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum VersionState {
    Queued,
    Indexing,
    Finalized,
    Error,
}

/// Who asked for a version: `Default` is `latest`; `Config` versions follow the default branch's
/// `previousVersions` and go when the owner drops them; `Folder` versions are the default ref's
/// versioned doc folders and go with them; `Operator` versions stay until removed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum VersionSource {
    Default,
    Config,
    Folder,
    Operator,
}

#[model]
pub struct LibraryVersion {
    pub id: u64,
    pub library_id: u64,
    pub label: String,
    pub git_ref: Option<String>,
    /// The folder of the repository this version is indexed from.
    pub docs_folder: Option<String>,
    pub commit_sha: Option<String>,
    /// A git id or digest of the documentation the last finalized run read; unchanged while the
    /// documentation is.
    pub docs_oid: Option<String>,
    /// When the head scan last asked about its repository; a release clears it, to be asked first.
    pub scanned_at: Option<Timestamp>,
    /// When the head scan last read it, which is what counts as watching it.
    pub read_at: Option<Timestamp>,
    #[default]
    pub is_default: bool,
    #[default]
    pub source: VersionSource,
    #[default]
    pub state: VersionState,
    pub error: Option<String>,
    /// The generation readers are served; 0 until the first index run finalizes.
    #[default]
    pub generation: i32,
    #[default]
    pub total_snippets: i64,
    #[default]
    pub total_tokens: i64,
    /// Only the README and examples were indexed, as the repository has no other docs.
    #[default]
    pub fallback: bool,
    pub indexed_at: Option<Timestamp>,
    /// When refresh last compared the ref with `commit_sha`.
    pub checked_at: Option<Timestamp>,
    /// Refresh checks that failed in a row.
    #[default]
    pub check_failures: i32,
    /// The embedding space of the served generation's vectors (`Embeddings::space`). A version in
    /// another space than the configured one answers from full text until a run finalizes in it
    /// (`library:reembed` starts one).
    pub embedding_space: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to]
    pub library: BelongsTo<Library>,
    #[has_many]
    pub snippets: HasMany<Snippet>,
}

#[factory(LibraryVersion)]
pub struct LibraryVersionFactory;

impl LibraryVersionFactory {
    fn definition(_fake: &mut Faker) -> impl IntoCreate<LibraryVersion> {
        create!(LibraryVersion {
            library: Library::factory(),
            label: "latest",
            is_default: true,
            embedding_space: Embeddings::current().space(),
        })
    }
}
