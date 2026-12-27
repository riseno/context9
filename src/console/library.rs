use std::collections::HashMap;

use context9_core::reputation;
use laravel::console::{Console, command};
use laravel::model::update;
use laravel::workflow::Started;

use crate::config::embeddings::Embeddings;
use crate::ingest::license;
use crate::ingest::register::{self, Named, RegisterError, Registered};
use crate::ingest::repo_config;
use crate::ingest::versions::{self, VersionError};
use crate::models::{
    Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Takedown, VersionSource, VersionState, takedown,
};
use crate::ondemand::status;
use crate::retrieval::trust;
use crate::workflows::{IndexLibraryVersion, ONDEMAND_QUEUE};

/// Add a library and index its documentation.
#[command("library:add")]
pub async fn add(
    /// For git, `owner/name` on GitHub or an https URL of the repository; otherwise the https URL
    /// of the llms.txt, the OpenAPI spec or the website's start page.
    target: String,
    /// Where the documentation comes from: git, llmstxt, openapi or website.
    #[arg(long, default_value = "git")]
    kind: LibraryKind,
    /// The branch or tag to index (default: the repository's default branch).
    #[arg(long = "ref")]
    git_ref: Option<String>,
    /// Clone from this URL instead, such as a mirror or (with INGEST_ALLOW_LOCAL) a local path.
    #[arg(long)]
    url: Option<String>,
    /// The project's documentation site, an https URL.
    #[arg(long = "docs-url")]
    docs_url: Option<String>,
    /// Index in this process instead of queueing the run.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let docs_url = docs_url
        .map(|raw| {
            // The value is not echoed: it may hold a password.
            repo_config::docs_url(&raw).ok_or_else(|| {
                laravel::Error::msg(
                    "--docs-url must be an https URL of a named host, without a port, credentials or a fragment",
                )
            })
        })
        .transpose()?;
    let named = Named {
        docs_url: docs_url.map(String::from),
        ..Named::default()
    };
    let Registered { library, version } =
        match register::register_named(kind, &target, git_ref.as_deref(), url.as_deref(), named).await {
            Ok(registered) => registered,
            Err(RegisterError::Exists(slug)) => {
                return Err(laravel::Error::msg(format!(
                    "{slug} is already added; run library:reindex {slug}"
                )));
            }
            Err(RegisterError::Other(error)) => return Err(error),
            Err(invalid) => return Err(laravel::Error::msg(invalid.to_string())),
        };
    console.info(format!("Added {}.", library.slug));
    index(IndexLibraryVersion::new(version.id), &library, sync, console).await
}

/// Index a library's default version again, even when its source has not changed.
#[command("library:reindex")]
pub async fn reindex(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// Index in this process instead of queueing the run.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    let version = default_version(&library).await?;
    index(IndexLibraryVersion::forced(version.id), &library, sync, console).await
}

/// Take over an on-demand library, so that it gets the operator's limits, and index it again.
#[command("library:adopt")]
pub async fn adopt(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// Index in this process instead of queueing the run.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let mut library = find(&slug).await?;
    if library.origin == LibraryOrigin::Operator {
        return Err(laravel::Error::msg(format!(
            "{} is already the operator's",
            library.slug
        )));
    }
    if Takedown::covers(&library.slug, &library.repo_url).await? {
        return Err(laravel::Error::msg(takedown::REASON));
    }
    let version = default_version(&library).await?;
    if library.state == LibraryState::Disallowed {
        return Err(laravel::Error::msg(status::reason(version.error.as_deref())));
    }
    // The pipeline checks the licence of on-demand libraries only.
    if library.license.as_deref().and_then(license::known).is_none() {
        return Err(laravel::Error::msg(license::not_indexed(library.license.as_deref())));
    }
    update!(library {
        origin: LibraryOrigin::Operator
    })
    .await?;
    console.info(format!("Adopted {}.", library.slug));
    index(IndexLibraryVersion::forced(version.id), &library, sync, console).await
}

/// Check every version of a library for a new commit now, and start runs for those that moved.
#[command("library:refresh")]
pub async fn refresh(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// Index every version again, changed or not.
    #[arg(long)]
    force: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    let versions = library.versions().get().await?;
    let summary = crate::ingest::refresh::check_versions(&library, &versions, force).await?;
    console.success(format!(
        "Checked {} versions: {} started, {} failed.",
        summary.checked, summary.started, summary.failed
    ));
    Ok(())
}

/// Queue a forced re-index of every served version embedded in another space than the configured
/// one (`EMBEDDINGS_MODEL` and `EMBEDDINGS_REQUEST_DIMENSIONS`); each answers from full text until
/// its run finalizes. A version with a run already is left to it: run this again once the queues
/// are idle, and it queues only what is still in another space.
#[command("library:reembed")]
pub async fn reembed(console: &mut Console) -> laravel::Result<()> {
    let space = Embeddings::current().space();
    // ponytail: one bind parameter per active library, under Postgres's 65,535 up to tens of
    // thousands of libraries; join in SQL past that.
    let origins: HashMap<u64, LibraryOrigin> = Library::query()
        .filter(Library::state.eq(LibraryState::Active))
        .get()
        .await?
        .into_iter()
        .map(|library| (library.id, library.origin))
        .collect();
    let stale = LibraryVersion::query()
        .filter(
            LibraryVersion::library_id.is_in(origins.keys().copied())
                & LibraryVersion::generation.gt(0)
                & (LibraryVersion::embedding_space.is_null() | LibraryVersion::embedding_space.ne(&space)),
        )
        .order_by(LibraryVersion::id)
        .get()
        .await?;
    let (mut queued, mut snippets, mut running) = (0, 0, 0);
    for version in stale {
        match IndexLibraryVersion::forced(version.id)
            .start_once(origins[&version.library_id])
            .await?
        {
            Started::Existing(_) => running += 1,
            _ => {
                queued += 1;
                snippets += version.total_snippets;
            }
        }
    }
    console.success(format!(
        "Queued {queued} versions to re-embed in {space}, about {snippets} snippets (fewer where versions share text)."
    ));
    if running > 0 {
        console.info(format!(
            "{running} versions already have a run; run library:reembed again once the queues are idle."
        ));
    }
    Ok(())
}

/// Compute the trust score (Source Reputation) of one library, or of every library.
#[command("library:trust")]
pub async fn score_trust(
    /// The library ID, such as `/owner/name`; every library when left out.
    slug: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    match slug {
        Some(slug) => {
            let library = find(&slug).await?;
            let score = trust::recompute(library.id).await?;
            console.success(format!("{}: {score:.2} ({}).", library.slug, reputation(Some(score))));
        }
        None => console.success(format!("Scored {} libraries.", trust::recompute_all().await?)),
    }
    Ok(())
}

/// Switch a library's docs site on or off, whatever `DOCS_SITE_MAX_PAGES` says. Takes effect at
/// the library's next index run.
#[command("library:docs-site")]
pub async fn docs_site(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// Crawl the site at the library's docs URL; needs --licence.
    #[arg(long)]
    enable: bool,
    /// Stop crawling it for this library.
    #[arg(long)]
    disable: bool,
    /// What you checked of the site's licence, where and when.
    #[arg(long)]
    licence: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    if enable == disable {
        return Err(laravel::Error::msg("pass --enable or --disable"));
    }
    let licence = licence
        .map(|note| note.trim().to_owned())
        .filter(|note| !note.is_empty());
    let mut library = find(&slug).await?;
    if disable {
        if licence.is_some() {
            return Err(laravel::Error::msg("--licence goes with --enable"));
        }
        update!(library {
            docs_site_enabled: false,
            docs_site_licence: None::<String>
        })
        .await?;
        console.success(format!("Docs site off for {}.", library.slug));
    } else {
        let Some(licence) = licence.filter(|note| note.chars().count() <= 300) else {
            return Err(laravel::Error::msg(
                "--enable needs --licence \"<what you checked, where, when>\", at most 300 characters",
            ));
        };
        if library.origin != LibraryOrigin::Operator {
            return Err(laravel::Error::msg(format!(
                "{} is on-demand; only the operator's libraries get a docs site",
                library.slug
            )));
        }
        if library.kind != LibraryKind::Git {
            return Err(laravel::Error::msg(format!(
                "{} is not a git repository; a docs site only supplements one",
                library.slug
            )));
        }
        let Some(url) = library.docs_url.as_deref().and_then(repo_config::docs_url) else {
            return Err(laravel::Error::msg(format!(
                "{0} has no docs URL; set one with library:add --docs-url after library:remove {0}, which also \
                 deletes the library's feedback and query statistics",
                library.slug
            )));
        };
        update!(library {
            docs_site_enabled: true,
            docs_site_licence: Some(licence)
        })
        .await?;
        console.success(format!(
            "Docs site {url} on for {}; it is crawled only while the repository's own docs are thin.",
            library.slug
        ));
    }
    console.info(format!("Run library:reindex {} to apply it.", library.slug));
    Ok(())
}

/// List the libraries, with the licence note of each switched-on docs site.
#[command("library:list")]
pub async fn list(console: &mut Console) -> laravel::Result<()> {
    for library in Library::query().order_by(Library::slug).get().await? {
        let site = library
            .docs_site_licence
            .map(|note| format!("  docs site on: {note}"))
            .unwrap_or_default();
        console.line(format!("{}{site}", library.slug));
    }
    Ok(())
}

/// Remove a library with its versions and snippets.
#[command("library:remove")]
pub async fn remove(
    /// The library ID, such as `/owner/name`.
    slug: String,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    let slug = library.slug.clone();
    library.delete().await?;
    console.success(format!("Removed {slug}."));
    Ok(())
}

/// Add a version of a git library from one of its branches or tags, and index it.
#[command("library:version:add")]
pub async fn version_add(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// The branch or tag; it is also the version's label.
    git_ref: String,
    /// Index in this process instead of queueing the run.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    let version = versions::add(&library, &git_ref, VersionSource::Operator)
        .await
        .map_err(version_error)?;
    console.info(format!("Added {} {}.", library.slug, version.label));
    index(IndexLibraryVersion::new(version.id), &library, sync, console).await
}

/// Remove a version of a library with its snippets; `latest` stays.
#[command("library:version:remove")]
pub async fn version_remove(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// The version's label, such as `v1.2.3`.
    label: String,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    versions::remove(&library, &label).await.map_err(version_error)?;
    console.success(format!("Removed {} {label}.", library.slug));
    Ok(())
}

/// Add the newest release tags of a git library that are not versions yet, and index them.
#[command("library:version:discover")]
pub async fn version_discover(
    /// The library ID, such as `/owner/name`.
    slug: String,
    /// The most tags to add.
    #[arg(long, default_value_t = 3)]
    limit: usize,
    /// Index in this process instead of queueing the runs.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let library = find(&slug).await?;
    if library.kind != LibraryKind::Git {
        return Err(version_error(VersionError::Invalid(
            "only git libraries have versions".to_owned(),
        )));
    }
    let tags = versions::discover(&library, limit).await?;
    if tags.is_empty() {
        console.info("No new release tags.");
    }
    for tag in tags {
        let version = versions::add(&library, &tag, VersionSource::Operator)
            .await
            .map_err(version_error)?;
        console.info(format!("Added {} {tag}.", library.slug));
        index(IndexLibraryVersion::new(version.id), &library, sync, console).await?;
    }
    Ok(())
}

fn version_error(error: VersionError) -> laravel::Error {
    match error {
        VersionError::Other(error) => error,
        error => laravel::Error::msg(error.to_string()),
    }
}

async fn find(slug: &str) -> laravel::Result<Library> {
    let slug = register::normalize_slug(slug).map_err(|error| laravel::Error::msg(error.to_string()))?;
    Library::query().filter(Library::slug.eq(&slug)).first_or_fail().await
}

async fn default_version(library: &Library) -> laravel::Result<LibraryVersion> {
    LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
        .first_or_fail()
        .await
}

async fn index(run: IndexLibraryVersion, library: &Library, sync: bool, console: &mut Console) -> laravel::Result<()> {
    let version_id = run.library_version_id;
    let start = run.pending_start(library.origin);
    let start = if sync { start.on_connection("sync") } else { start };
    register::ensure_started(start.await?, sync)?;
    if !sync {
        console.info(format!(
            "Indexing is queued; run `laravel queue:work --queue=indexing,default` (and one with `--queue={ONDEMAND_QUEUE}`) to process it."
        ));
        return Ok(());
    }

    let version = LibraryVersion::find_or_fail(version_id).await?;
    if version.state != VersionState::Finalized {
        return Err(laravel::Error::msg(format!(
            "indexing failed: {}",
            version.error.as_deref().unwrap_or("unknown error")
        )));
    }
    console.success(format!(
        "Indexed {} snippets ({} tokens) at {}.",
        version.total_snippets,
        version.total_tokens,
        version.commit_sha.as_deref().unwrap_or("?")
    ));
    Ok(())
}
