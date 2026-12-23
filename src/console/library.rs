use laravel::console::{Console, command};

use crate::ingest::register::{self, RegisterError, Registered};
use crate::models::{Library, LibraryKind, LibraryVersion, VersionState};
use crate::workflows::IndexLibraryVersion;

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
    /// Index in this process instead of queueing the run.
    #[arg(long)]
    sync: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let Registered { library, version } =
        match register::register(kind, &target, git_ref.as_deref(), url.as_deref()).await {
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
    index(version.id, sync, console).await
}

/// Index a library's default version again.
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
    let version = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
        .first_or_fail()
        .await?;
    index(version.id, sync, console).await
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

async fn find(slug: &str) -> laravel::Result<Library> {
    let slug = register::normalize_slug(slug).map_err(|error| laravel::Error::msg(error.to_string()))?;
    Library::query().filter(Library::slug.eq(&slug)).first_or_fail().await
}

async fn index(version_id: u64, sync: bool, console: &mut Console) -> laravel::Result<()> {
    let start = IndexLibraryVersion {
        library_version_id: version_id,
    }
    .start();
    let start = if sync { start.on_connection("sync") } else { start };
    register::ensure_started(start.unique(format!("index.{version_id}")).await?, sync)?;
    if !sync {
        console.info("Indexing is queued; run `laravel queue:work --queue=indexing` to process it.");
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
