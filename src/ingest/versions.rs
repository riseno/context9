//! A git library's versions besides `latest`, each indexed from its own branch or tag, within
//! `INGEST_MAX_VERSIONS`.

use context9_core::version::{parse_label, sort_newest};
use laravel::model::create;

use crate::config::ingest::Ingest;
use crate::ingest::git;
use crate::models::{Library, LibraryKind, LibraryVersion, VersionSource};

#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Exists(String),
    #[error("a library holds at most {0} versions")]
    TooMany(usize),
    #[error("{0}")]
    Other(laravel::Error),
}

// `laravel::Error` isn't a `std::error::Error`, so thiserror's `#[from]` can't take it.
impl From<laravel::Error> for VersionError {
    fn from(error: laravel::Error) -> Self {
        VersionError::Other(error)
    }
}

/// Letters, digits and `._/-`, 1 to 200 characters, not starting with `-` or `/`, no `..`, and
/// not `latest`, which names the default version. Checked before a name reaches any git argument.
pub fn is_ref_name(name: &str) -> bool {
    (1..=200).contains(&name.len())
        && !name.starts_with(['-', '/'])
        && !name.contains("..")
        && !name.eq_ignore_ascii_case("latest")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
}

/// Creates a queued version `label = git_ref = ref_name` once the name is valid, the library has
/// room, the label is free (in any case) and the ref exists in the repository.
pub async fn add(library: &Library, ref_name: &str, source: VersionSource) -> Result<LibraryVersion, VersionError> {
    if library.kind != LibraryKind::Git {
        return Err(VersionError::Invalid("only git libraries have versions".to_owned()));
    }
    if !is_ref_name(ref_name) {
        return Err(VersionError::Invalid(
            "a version must be a branch or tag name of letters, digits and ._/-".to_owned(),
        ));
    }
    let versions = of(library).await?;
    if versions
        .iter()
        .any(|version| version.label.eq_ignore_ascii_case(ref_name))
    {
        return Err(VersionError::Exists(format!(
            "{} already has version {ref_name}",
            library.slug
        )));
    }
    let cap = Ingest::current().max_versions;
    if versions.len() >= cap {
        return Err(VersionError::TooMany(cap));
    }
    git::resolve_ref(&library.repo_url, Some(ref_name))
        .await
        .map_err(|error| VersionError::Invalid(error.to_string()))?;
    Ok(create!(LibraryVersion {
        library,
        label: ref_name,
        git_ref: ref_name,
        source,
    })
    .await?)
}

/// Deletes a version other than `latest` with its documents and snippets.
pub async fn remove(library: &Library, label: &str) -> Result<(), VersionError> {
    let version = of(library)
        .await?
        .into_iter()
        .find(|version| version.label.eq_ignore_ascii_case(label));
    match version {
        None => Err(VersionError::Invalid(format!(
            "{} has no version {label}",
            library.slug
        ))),
        Some(version) if version.is_default => Err(VersionError::Invalid(
            "the default version cannot be removed".to_owned(),
        )),
        // Documents, snippets and runs cascade.
        Some(version) => Ok(version.delete().await?),
    }
}

/// The repository's release tags (semver, no prerelease) not added yet, newest first, at most
/// `limit` and the room left under `INGEST_MAX_VERSIONS`.
pub async fn discover(library: &Library, limit: usize) -> laravel::Result<Vec<String>> {
    let versions = of(library).await?;
    let room = Ingest::current().max_versions.saturating_sub(versions.len());
    let mut tags: Vec<String> = git::list_tags(&library.repo_url)
        .await?
        .into_iter()
        .filter(|tag| parse_label(tag).is_some_and(|version| version.pre.is_empty()))
        .filter(|tag| !versions.iter().any(|version| version.label.eq_ignore_ascii_case(tag)))
        .collect();
    sort_newest(&mut tags);
    tags.truncate(limit.min(room));
    Ok(tags)
}

async fn of(library: &Library) -> laravel::Result<Vec<LibraryVersion>> {
    LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id))
        .get()
        .await
}
