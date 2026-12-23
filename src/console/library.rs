use laravel::console::{Console, command};
use laravel::model::create;

use crate::models::{Library, LibraryVersion, VersionState};
use crate::workflows::IndexLibraryVersion;

/// Add a GitHub repository as a library and index its Markdown docs.
#[command("library:add")]
pub async fn add(
    /// `owner/name` on GitHub, or an https URL of the repository.
    repo: String,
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
    let (slug, name, repo_url) = parse_repo(&repo)?;
    if Library::first_where(Library::slug.eq(&slug)).await?.is_some() {
        return Err(laravel::Error::msg(format!(
            "{slug} is already added; run library:reindex {slug}"
        )));
    }
    let library = create!(Library {
        slug: &slug,
        title: name,
        description: "",
        repo_url: url.unwrap_or(repo_url),
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        git_ref,
        is_default: true,
    })
    .await?;
    console.info(format!("Added {slug}."));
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
    let library = Library::query().filter(Library::slug.eq(&slug)).first_or_fail().await?;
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
    Library::query()
        .filter(Library::slug.eq(&slug))
        .first_or_fail()
        .await?
        .delete()
        .await?;
    console.success(format!("Removed {slug}."));
    Ok(())
}

async fn index(version_id: u64, sync: bool, console: &mut Console) -> laravel::Result<()> {
    let start = IndexLibraryVersion {
        library_version_id: version_id,
    }
    .start();
    let start = if sync { start.on_connection("sync") } else { start };
    start.unique(format!("index.{version_id}")).await?;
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

/// The library ID, display name and clone URL for `owner/name` or an https repository URL.
fn parse_repo(repo: &str) -> laravel::Result<(String, String, String)> {
    let (host, path) = match repo.strip_prefix("https://") {
        Some(rest) => rest.split_once('/').unwrap_or((rest, "")),
        None => ("github.com", repo),
    };
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match path.split('/').collect::<Vec<_>>().as_slice() {
        [owner, name] if valid(owner) && valid(name) && !host.is_empty() => Ok((
            format!("/{owner}/{name}").to_lowercase(),
            (*name).to_owned(),
            format!("https://{host}/{owner}/{name}"),
        )),
        _ => Err(laravel::Error::msg(format!(
            "expected `owner/name` or https://host/owner/name, got `{repo}`"
        ))),
    }
}
