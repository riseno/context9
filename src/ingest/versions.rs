//! A git library's versions besides `latest`, each indexed from its own branch or tag, or from a
//! versioned doc folder of `latest`'s, within `INGEST_MAX_VERSIONS`.

use context9_core::version::{MAX_REQUEST_CHARS, parse_label, sort_newest};
use laravel::model::create;

use crate::config::ingest::Ingest;
use crate::ingest::doc_folders::{self, VersionedFolder};
use crate::ingest::git;
use crate::ingest::repo_config::RepoConfig;
use crate::models::{Library, LibraryKind, LibraryVersion, VersionSource, VersionState};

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

/// Letters, digits and `._/-`, 1 to 100 characters (the longest version a request can name), not
/// starting with `-` or `/`, no `..`, and not `latest`, which names the default version. Checked
/// before a name reaches any git argument.
pub fn is_ref_name(name: &str) -> bool {
    (1..=MAX_REQUEST_CHARS).contains(&name.len())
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

/// What [`sync_config`] or [`sync_folders`] changed.
#[derive(Debug, Default)]
pub struct Synced {
    /// Versions besides the default that are queued and were never indexed, such as the ones the
    /// config just added, to start runs for.
    pub queued: Vec<u64>,
    pub removed: usize,
    pub warnings: Vec<String>,
}

/// For the default version's run: makes the library's `Config` versions match the config's
/// `previousVersions`: valid tag names (`latest` and repeats ignored) that the repository has,
/// within `INGEST_MAX_VERSIONS`. `Config` versions no longer listed are deleted with their
/// documents; `Operator` and `Default` versions are never touched. Problems are warnings.
pub async fn sync_config(library: &Library, config: &RepoConfig) -> laravel::Result<Synced> {
    let mut synced = Synced::default();
    let mut wanted: Vec<&str> = Vec::new();
    let mut invalid = 0;
    for entry in &config.previous_versions {
        match entry.tag.trim() {
            tag if !is_ref_name(tag) => invalid += 1,
            tag if wanted.iter().any(|wanted| wanted.eq_ignore_ascii_case(tag)) => {}
            tag => wanted.push(tag),
        }
    }
    if invalid > 0 {
        synced.warnings.push(format!(
            "{invalid} `previousVersions` entries are not tag names; ignored"
        ));
    }
    let listed = |label: &str| wanted.iter().any(|wanted| wanted.eq_ignore_ascii_case(label));
    let versions = of(library).await?;
    for version in &versions {
        if version.source == VersionSource::Config && !listed(&version.label) {
            // Documents, snippets and runs cascade.
            version.clone().delete().await?;
            synced.removed += 1;
        }
    }
    let missing: Vec<&str> = wanted
        .iter()
        .copied()
        .filter(|tag| !versions.iter().any(|version| version.label.eq_ignore_ascii_case(tag)))
        .collect();
    if !missing.is_empty() {
        add_listed(library, &missing, &mut synced.warnings).await;
    }
    synced.queued = queued(library).await?;
    Ok(synced)
}

/// For the default version's run: makes the library's `Folder` versions match the checkout's
/// versioned doc folders, newest first within `INGEST_MAX_VERSIONS`. Each is a version of the
/// default version's ref, indexed from its folder alone. Problems are warnings.
pub async fn sync_folders(library: &Library, folders: &[VersionedFolder]) -> laravel::Result<Synced> {
    let mut synced = Synced::default();
    let found = |version: &LibraryVersion| {
        folders.iter().find(|folder| {
            version.docs_folder.as_ref() == Some(&folder.path) && version.label.eq_ignore_ascii_case(&folder.label)
        })
    };
    let (gone, versions): (Vec<_>, Vec<_>) = of(library)
        .await?
        .into_iter()
        .partition(|version| version.source == VersionSource::Folder && found(version).is_none());
    for version in gone {
        // Documents, snippets and runs cascade.
        version.delete().await?;
        synced.removed += 1;
    }
    let git_ref = versions
        .iter()
        .find(|version| version.is_default)
        .and_then(|version| version.git_ref.clone());
    let new = folders
        .iter()
        .filter(|folder| !versions.iter().any(|version| found(version) == Some(*folder)));
    let taken: Vec<&str> = versions.iter().map(|version| version.label.as_str()).collect();
    let cap = Ingest::current().max_versions;
    let [picked, collided, over] = doc_folders::pick(new, &taken, cap.saturating_sub(versions.len()));
    for folder in picked {
        create!(LibraryVersion {
            library,
            label: folder.label.as_str(),
            git_ref: git_ref.clone(),
            docs_folder: folder.path.as_str(),
            source: VersionSource::Folder,
        })
        .await?;
    }
    if let Some(folder) = collided.first() {
        synced.warnings.push(format!(
            "{} versioned doc folder(s) skipped, as their version exists; the first is `{}`",
            collided.len(),
            folder.path
        ));
    }
    if !over.is_empty() {
        synced.warnings.push(format!(
            "{} versioned doc folder(s) do not fit under the {cap}-version cap; ignored",
            over.len()
        ));
    }
    synced.queued = queued(library).await?;
    Ok(synced)
}

/// Versions besides the default that are queued and were never indexed.
async fn queued(library: &Library) -> laravel::Result<Vec<u64>> {
    Ok(of(library)
        .await?
        .into_iter()
        .filter(|version| !version.is_default && version.generation == 0 && version.state == VersionState::Queued)
        .map(|version| version.id)
        .collect())
}

/// Adds the `missing` tags the repository has, in order, until the version cap.
async fn add_listed(library: &Library, missing: &[&str], warnings: &mut Vec<String>) {
    let Ok(tags) = git::list_tags(&library.repo_url).await else {
        warnings.push("could not list the repository's tags; `previousVersions` not applied".to_owned());
        return;
    };
    let mut not_found = Vec::new();
    for tag in missing {
        let Some(tag) = tags.iter().find(|name| name.eq_ignore_ascii_case(tag)) else {
            not_found.push(*tag);
            continue;
        };
        match add(library, tag, VersionSource::Config).await {
            Ok(_) => {}
            Err(VersionError::TooMany(cap)) => {
                warnings.push(format!(
                    "`previousVersions` from `{tag}` on do not fit under the {cap}-version cap; ignored"
                ));
                break;
            }
            Err(_) => warnings.push(format!("`previousVersions` tag `{tag}` could not be added; ignored")),
        }
    }
    if let [first, rest @ ..] = not_found.as_slice() {
        let more = match rest.len() {
            0 => String::new(),
            count => format!(" and {count} more"),
        };
        warnings.push(format!(
            "`previousVersions` tag `{first}`{more} not found in the repository; ignored"
        ));
    }
}

async fn of(library: &Library) -> laravel::Result<Vec<LibraryVersion>> {
    LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id))
        .get()
        .await
}
