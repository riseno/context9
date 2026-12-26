//! `library:seed`: registers the seed list's libraries, a few indexing runs at a time. All its state
//! is the database's, so it may be stopped and run again.

use laravel::console::{Console, command};
use laravel::model::update;
use laravel::prelude::Inject;

use crate::config::limits::Limits;
use crate::config::seed::Seed;
use crate::ingest::register::{self, Named, RegisterError, Repo};
use crate::ingest::{host, license};
use crate::models::{Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Takedown, VersionState};
use crate::seed::Throttle;
use crate::seed::list::{self, Entry, Expect, Problem};
use crate::workflows::IndexLibraryVersion;

/// Fewer snippets than this is a thin library in `--report`.
const THIN_SNIPPETS: i64 = 10;

/// What the database holds for a list entry.
enum Held {
    Waiting,
    Withdrawn,
    Queued,
    Indexing,
    Served { snippets: i64, fallback: bool },
    Failed { reason: String, retry: Option<u64> },
}

/// Add the seed list's libraries and queue their indexing, a few at a time, up to the library cap.
#[command("library:seed")]
pub async fn seed(
    /// The seed list (default: `SEED_FILE`).
    #[arg(long)]
    file: Option<String>,
    /// Add at most this many libraries.
    #[arg(long)]
    limit: Option<usize>,
    /// Places of `LIBRARY_CAP` to leave free (default: `SEED_RESERVE`).
    #[arg(long)]
    reserve: Option<u64>,
    /// Seeded libraries queued or indexing at once (default: `SEED_MAX_INFLIGHT`).
    #[arg(long = "max-inflight")]
    max_inflight: Option<u64>,
    /// Print what would happen and change nothing.
    #[arg(long = "dry-run")]
    dry_run: bool,
    /// Queue the failed first runs again.
    #[arg(long = "retry-failed")]
    retry_failed: bool,
    /// Take this many entries, spread evenly through the list.
    #[arg(long)]
    sample: Option<usize>,
    /// Print where each entry stands and do nothing else.
    #[arg(long)]
    report: bool,
    throttle: Inject<dyn Throttle>,
    console: &mut Console,
) -> laravel::Result<()> {
    let config = Seed::current();
    let entries = load(file.as_deref().unwrap_or(&config.file))?;
    let entries = spread(entries, sample);
    if report {
        return print_report(&entries, console).await;
    }
    let cap = Limits::current().library_cap;
    let full_at = (cap > 0).then(|| cap.saturating_sub(reserve.unwrap_or(config.reserve)));
    let max_inflight = max_inflight.unwrap_or(config.max_inflight).max(1);
    let slugs = entries
        .iter()
        .map(|entry| Ok(repo(entry)?.slug))
        .collect::<laravel::Result<Vec<_>>>()?;
    // A run stopped between a registration and the queueing of its run leaves a version that
    // would be waited for for ever. A live run keeps this start a no-op.
    if !dry_run {
        for version in in_flight(&slugs).await? {
            queue(version.id).await?;
        }
    }

    let (mut added, mut failed, mut deferred) = (0, 0, 0);
    for (place, entry) in entries.iter().enumerate() {
        let repo = repo(entry)?;
        let slug = &repo.slug;
        match held(&repo).await? {
            Held::Waiting => {}
            Held::Withdrawn => {
                console.line(format!("{slug}: skipped (withdrawn)"));
                continue;
            }
            Held::Failed {
                retry: Some(version), ..
            } if retry_failed => {
                if dry_run {
                    console.line(format!("{slug}: would queue again"));
                } else {
                    wait_for_room(&slugs, max_inflight, &*throttle).await?;
                    retry(version).await?;
                    console.line(format!("{slug}: queued again"));
                }
                continue;
            }
            Held::Failed { reason, .. } => {
                console.line(format!("{slug}: failed: {reason}"));
                continue;
            }
            _ => {
                console.line(format!("{slug}: skipped (exists)"));
                continue;
            }
        }
        if limit.is_some_and(|limit| added >= limit) {
            break;
        }
        let would_hold = if dry_run { added as u64 } else { 0 };
        if let Some(full_at) = full_at
            && Library::counted().await? + would_hold >= full_at
        {
            let mut waiting = 0;
            for entry in &entries[place..] {
                waiting += usize::from(matches!(held(&self::repo(entry)?).await?, Held::Waiting));
            }
            console.line(format!("stopped at the cap: {added} added, {waiting} waiting"));
            break;
        }
        match refusal(&repo.url).await {
            Err(error) => {
                console.line(format!("{slug}: deferred: {error}"));
                deferred += 1;
            }
            Ok(Some(reason)) => {
                console.line(format!("{slug}: failed: {reason}"));
                failed += 1;
            }
            Ok(None) if dry_run => {
                console.line(format!("{slug}: would add"));
                added += 1;
            }
            Ok(None) => {
                wait_for_room(&slugs, max_inflight, &*throttle).await?;
                match add(entry).await {
                    Ok(()) => {
                        console.line(format!("{slug}: added"));
                        added += 1;
                    }
                    Err(RegisterError::Other(error)) => return Err(error),
                    Err(error) => {
                        console.line(format!("{slug}: failed: {error}"));
                        failed += 1;
                    }
                }
            }
        }
    }
    let verb = if dry_run { "would be added" } else { "added" };
    console.line(format!("{added} {verb}, {failed} failed, {deferred} deferred."));
    Ok(())
}

/// The list's entries. The count and the quotas are the committed list's own rules, not a
/// command's: any list of valid entries may be seeded.
fn load(path: &str) -> laravel::Result<Vec<Entry>> {
    let invalid = |problems: &[Problem]| laravel::Error::msg(format!("{path} is not a valid seed list: {problems:?}"));
    let json = std::fs::read(path).map_err(|error| laravel::Error::msg(format!("cannot read {path}: {error}")))?;
    let list = list::parse(&json).map_err(|problems| invalid(&problems))?;
    let any_count = Expect {
        total: list.entries.len(),
        quotas: Default::default(),
    };
    let mut problems = list::check(&list, any_count);
    problems.retain(|problem| !matches!(problem, Problem::OverQuota { .. }));
    match problems.is_empty() {
        true => Ok(list.entries),
        false => Err(invalid(&problems)),
    }
}

/// `count` entries spread evenly through the list, or all of them.
fn spread(entries: Vec<Entry>, count: Option<usize>) -> Vec<Entry> {
    let total = entries.len();
    let Some(count) = count.filter(|count| *count < total) else {
        return entries;
    };
    let mut wanted = (0..count).map(|index| index * total / count).peekable();
    entries
        .into_iter()
        .enumerate()
        .filter(|(place, _)| wanted.next_if_eq(place).is_some())
        .map(|(_, entry)| entry)
        .collect()
}

fn repo(entry: &Entry) -> laravel::Result<Repo> {
    register::parse_repo(&entry.repo).map_err(|error| laravel::Error::msg(error.to_string()))
}

async fn held(repo: &Repo) -> laravel::Result<Held> {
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
async fn refusal(url: &str) -> laravel::Result<Option<String>> {
    let Some(meta) = host::find(url).await? else {
        return Ok(Some("repository not found".to_owned()));
    };
    Ok(if meta.private {
        Some("repository is not public".to_owned())
    } else if meta.archived {
        Some("repository is archived".to_owned())
    } else if meta.license.as_deref().and_then(license::known).is_none() {
        Some(license::not_indexed(meta.license.as_deref()))
    } else {
        None
    })
}

async fn add(entry: &Entry) -> Result<(), RegisterError> {
    let named = Named {
        title: entry.title.clone(),
        docs_url: entry.docs_url.clone(),
    };
    let registered = register::register_named(LibraryKind::Git, &entry.repo, None, None, named).await?;
    Ok(queue(registered.version.id).await?)
}

async fn queue(version_id: u64) -> laravel::Result<()> {
    IndexLibraryVersion::new(version_id)
        .pending_start(LibraryOrigin::Operator)
        .await?;
    Ok(())
}

/// Queued first, so that the run it counts as in flight is never written over.
async fn retry(version_id: u64) -> laravel::Result<()> {
    update!(LibraryVersion::query().filter(LibraryVersion::id.eq(version_id)) {
        state: VersionState::Queued,
    })
    .await?;
    queue(version_id).await
}

/// The default versions queued or indexing of the operator's libraries the list names.
async fn in_flight(slugs: &[String]) -> laravel::Result<Vec<LibraryVersion>> {
    let ids: Vec<u64> = Library::query()
        .filter(Library::slug.is_in(slugs.iter().cloned()) & Library::origin.eq(LibraryOrigin::Operator))
        .get()
        .await?
        .into_iter()
        .map(|library| library.id)
        .collect();
    LibraryVersion::query()
        .filter(
            LibraryVersion::library_id.is_in(ids)
                & LibraryVersion::is_default.eq(true)
                & LibraryVersion::state.is_in([VersionState::Queued, VersionState::Indexing]),
        )
        .get()
        .await
}

async fn wait_for_room(slugs: &[String], max_inflight: u64, throttle: &dyn Throttle) -> laravel::Result<()> {
    while in_flight(slugs).await?.len() as u64 >= max_inflight {
        throttle.wait().await;
    }
    Ok(())
}

async fn print_report(entries: &[Entry], console: &mut Console) -> laravel::Result<()> {
    let [mut served, mut indexing, mut queued, mut waiting, mut withdrawn] = [0; 5];
    let (mut failures, mut thin) = (Vec::new(), Vec::new());
    for entry in entries {
        let repo = repo(entry)?;
        let slug = &repo.slug;
        let line = match held(&repo).await? {
            Held::Served { snippets, fallback } => {
                served += 1;
                let mark = if fallback { ", fallback" } else { "" };
                if fallback || snippets < THIN_SNIPPETS {
                    thin.push(format!("  {slug} ({snippets} snippets{mark})"));
                }
                format!("served, {snippets} snippets{mark}")
            }
            Held::Failed { reason, .. } => {
                failures.push(format!("  {slug}: {reason}"));
                format!("failed: {reason}")
            }
            Held::Indexing => {
                indexing += 1;
                "indexing".to_owned()
            }
            Held::Queued => {
                queued += 1;
                "queued".to_owned()
            }
            Held::Waiting => {
                waiting += 1;
                "waiting".to_owned()
            }
            Held::Withdrawn => {
                withdrawn += 1;
                "withdrawn".to_owned()
            }
        };
        console.line(format!("{slug}: {line}"));
    }
    console.line(format!(
        "{served} served, {indexing} indexing, {queued} queued, {} failed, {waiting} waiting, {withdrawn} withdrawn.",
        failures.len()
    ));
    for (heading, lines) in [("Failed:", failures), ("Thin:", thin)] {
        if !lines.is_empty() {
            console.line(format!("{heading}\n{}", lines.join("\n")));
        }
    }
    Ok(())
}
