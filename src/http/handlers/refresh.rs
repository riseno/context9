use context9_core::LibraryId;
use laravel::prelude::*;

use super::{ApiError, operator, required};
use crate::ingest::refresh::{self, RunSummary};
use crate::models::{Library, LibraryVersion, Takedown, takedown};

#[laravel::input]
#[serde(rename_all = "camelCase")]
pub struct RefreshLibrary {
    library_id: Option<String>,
    version: Option<String>,
    #[serde(default)]
    force: bool,
}

/// `POST /api/v2/refresh`: checks a library's versions (or one, by label) for a new commit now and
/// starts runs for those that moved, or for all with `force`; a library taken down is a `409`.
/// Operator-only (`INGEST_ADMIN_TOKEN`).
pub async fn store(request: Request) -> laravel::Result<(StatusCode, Json<RunSummary>)> {
    operator(&request)?;
    let body: RefreshLibrary = request
        .json()
        .map_err(|_| ApiError::InvalidRequest("the body must be JSON with a `libraryId` string"))?;
    let id: LibraryId = required("libraryId", body.library_id.as_deref())
        .map_err(|_| ApiError::InvalidRequest("the body must be JSON with a `libraryId` string"))?
        .parse()
        .map_err(ApiError::from)?;
    let library = Library::first_where(Library::slug.eq(id.slug()))
        .await?
        .ok_or(ApiError::NotFound)?;
    if Takedown::covers(&library.slug, &library.repo_url).await? {
        return Err(ApiError::Conflict(takedown::REASON.to_owned()).into());
    }
    let mut versions = LibraryVersion::query().filter(LibraryVersion::library_id.eq(library.id));
    if let Some(label) = body.version.or(id.version) {
        versions = versions.filter(LibraryVersion::label.eq(label));
    }
    let versions = versions.get().await?;
    if versions.is_empty() {
        return Err(ApiError::VersionNotFound.into());
    }
    let summary = refresh::check_versions(&library, &versions, body.force).await?;
    Ok((StatusCode::ACCEPTED, Json(summary)))
}
