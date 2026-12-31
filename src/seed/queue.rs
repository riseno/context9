//! One list entry's way into the catalogue: where it stands, why its host refuses it, and its
//! registration and first run. `library:seed` and discovery's drain share it.

use laravel::db;

use crate::ingest::host::{self, RepoMeta};
use crate::ingest::license;
use crate::ingest::register::{self, Named, RegisterError, Repo};
use crate::models::{Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Takedown, VersionState};
use crate::seed::list::Entry;
use crate::workflows::IndexLibraryVersion;

/// What the database holds for a list entry.
pub(crate) enum Held {
    Waiting,
    Withdrawn,
    Queued,
    Indexing,
    Served {
        version: u64,
        snippets: i64,
        fallback: bool,
    },
    Failed {
        reason: String,
        retry: Option<u64>,
    },
}

pub(crate) fn repo(entry: &Entry) -> laravel::Result<Repo> {
    register::parse_repo(&entry.repo).map_err(|error| laravel::Error::msg(error.to_string()))
}

pub(crate) async fn held(repo: &Repo) -> laravel::Result<Held> {
    if Takedown::covers(&repo.slug, &repo.url).await? {
        return Ok(Held::Withdrawn);
    }
    let Some(library) = Library::first_where(Library::slug.eq(&repo.slug)).await? else {
        return Ok(Held::Waiting);
    };
    let failed = |reason: String| Held::Failed { reason, retry: None };
    match library.state {
        LibraryState::Disallowed => return Ok(Held::Withdrawn),
        LibraryState::Redirect => {
            let target = library.redirect_to.as_deref().unwrap_or("another library");
            return Ok(failed(format!("moved by its owner to {target}")));
        }
        LibraryState::Queued | LibraryState::Active => {}
    }
    let Some(version) =
        LibraryVersion::first_where(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
            .await?
    else {
        return Ok(failed("it has no default version".to_owned()));
    };
    Ok(match version.state {
        _ if version.generation > 0 => Held::Served {
            version: version.id,
            snippets: version.total_snippets,
            fallback: version.fallback,
        },
        VersionState::Error => Held::Failed {
            reason: version.error.as_deref().unwrap_or("unknown error").replace('\n', " "),
            retry: (library.origin == LibraryOrigin::Operator).then_some(version.id),
        },
        VersionState::Queued => Held::Queued,
        VersionState::Indexing | VersionState::Finalized => Held::Indexing,
    })
}

/// Why the repository is not added, as its host describes it; an error when the host did not
/// answer, so the next run asks again.
pub(crate) async fn refusal(url: &str) -> laravel::Result<Option<String>> {
    Ok(unfit(host::find(url).await?.as_ref()))
}

/// Why a repository its host describes so is not added; `None` metadata is no repository.
pub(crate) fn unfit(meta: Option<&RepoMeta>) -> Option<String> {
    let Some(meta) = meta else {
        return Some("repository not found".to_owned());
    };
    if meta.private {
        Some("repository is not public".to_owned())
    } else if meta.archived {
        Some("repository is archived".to_owned())
    } else if meta.license.as_deref().and_then(license::known).is_none() {
        Some(license::not_indexed(meta.license.as_deref()))
    } else {
        None
    }
}

pub(crate) async fn add(entry: &Entry) -> Result<(), RegisterError> {
    let named = Named {
        title: entry.title.clone(),
        docs_url: entry.docs_url.clone(),
    };
    let registered = register::register_named(LibraryKind::Git, &entry.repo, None, None, named).await?;
    Ok(queue(registered.version.id).await?)
}

pub(crate) async fn queue(version_id: u64) -> laravel::Result<()> {
    IndexLibraryVersion::new(version_id)
        .pending_start(LibraryOrigin::Operator)
        .await?;
    Ok(())
}

pub(crate) async fn db_bytes() -> laravel::Result<u64> {
    Ok(db::query!("SELECT pg_database_size(current_database())")
        .scalar::<i64>()
        .await?
        .unwrap_or(0)
        .unsigned_abs())
}
