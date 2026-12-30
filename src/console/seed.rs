//! `library:seed`: registers the seed list's libraries, a few indexing runs at a time. All its state
//! is the database's, so it may be stopped and run again. `seed:check`: asks the host whether the
//! list still holds.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use laravel::console::{Console, command};
use laravel::db;
use laravel::model::update;
use laravel::prelude::Inject;
use laravel::task;
use laravel::time::Timestamp;

use crate::config::limits::Limits;
use crate::config::ondemand::OnDemand;
use crate::config::seed::Seed;
use crate::ingest::host::{self, RepoMeta};
use crate::ingest::license;
use crate::ingest::register::{self, Named, RegisterError, Repo};
use crate::models::{
    IndexRun, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Takedown, VersionState,
};
use crate::seed::Throttle;
use crate::seed::list::{self, Entry, Expect, MIN_STARS, Problem};
use crate::workflows::IndexLibraryVersion;

/// Fewer snippets than this is a thin library in `--report`.
const THIN_SNIPPETS: i64 = 10;
/// The committed list, built in: the deploy need not ship the file.
const COMMITTED: &[u8] = include_bytes!("../../seed/libraries.json");
/// While waiting, say so at the first wait and at every this many: a minute of them. A console that
/// stays silent for 15 is ended.
const WAITS_PER_NOTICE: usize = 4;
/// After the time limit, how long the runs in flight are still waited for.
const DRAIN_SECONDS: u64 = 3 * 60;

/// What the database holds for a list entry.
enum Held {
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

/// What ends a seeding run before the list does.
struct Bounds {
    started: Timestamp,
    max_seconds: Option<u64>,
    max_db_bytes: Option<u64>,
    full_at: Option<u64>,
}

enum Stop {
    Time,
    Size { held: u64, limit: u64 },
    Cap,
}

impl Bounds {
    fn seconds(&self) -> u64 {
        u64::try_from(laravel::now().timestamp().duration_since(self.started).as_secs()).unwrap_or(0)
    }

    /// Why nothing more may be added now.
    async fn stop(&self, would_hold: u64) -> laravel::Result<Option<Stop>> {
        if self.max_seconds.is_some_and(|max| self.seconds() >= max) {
            return Ok(Some(Stop::Time));
        }
        if let Some(limit) = self.max_db_bytes {
            let held = db::query!("SELECT pg_database_size(current_database())")
                .scalar::<i64>()
                .await?
                .unwrap_or(0)
                .unsigned_abs();
            if held >= limit {
                return Ok(Some(Stop::Size { held, limit }));
            }
        }
        Ok(match self.full_at {
            Some(full_at) if Library::counted().await? + would_hold >= full_at => Some(Stop::Cap),
            _ => None,
        })
    }
}

/// Add the seed list's libraries and queue their indexing, a few at a time, up to the library cap.
#[command("library:seed")]
pub async fn seed(
    /// The seed list (default: `SEED_FILE`, else the committed list this build holds).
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
    /// Take this many entries, each registry's share spread evenly through the list.
    #[arg(long)]
    sample: Option<usize>,
    /// Print where each entry stands and do nothing else.
    #[arg(long)]
    report: bool,
    /// Stop adding after this many minutes, 0 for no limit (default: `SEED_MAX_MINUTES`).
    #[arg(long = "max-minutes")]
    max_minutes: Option<u64>,
    /// Add nothing to a database of this many bytes, 0 for no limit (default: `SEED_MAX_DB_BYTES`).
    #[arg(long = "max-db-bytes")]
    max_db_bytes: Option<u64>,
    throttle: Inject<dyn Throttle>,
    console: &mut Console,
) -> laravel::Result<()> {
    let config = Seed::current();
    let entries = load(list_file(file).as_deref())?;
    let entries = spread(entries, sample);
    if report {
        return print_report(&entries, console).await;
    }
    let cap = Limits::current().library_cap;
    let bounds = Bounds {
        started: laravel::now().timestamp(),
        max_seconds: Some(max_minutes.unwrap_or(config.max_minutes).saturating_mul(60)).filter(|max| *max > 0),
        max_db_bytes: Some(max_db_bytes.unwrap_or(config.max_db_bytes)).filter(|max| *max > 0),
        full_at: (cap > 0).then(|| cap.saturating_sub(reserve.unwrap_or(config.reserve))),
    };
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
    // The places a dry run would have taken, which the database does not show.
    let mut would_hold = 0;
    // Why the list was left, and the place of the first entry not looked at.
    let mut stopped = None;
    for (place, entry) in entries.iter().enumerate() {
        let repo = repo(entry)?;
        let slug = &repo.slug;
        match held(&repo).await? {
            Held::Waiting => {}
            Held::Failed { retry: Some(_), .. } if retry_failed => {
                if !dry_run {
                    wait_for(&slugs, max_inflight, 0, &bounds, &*throttle, console).await?;
                }
                match held(&repo).await? {
                    Held::Failed {
                        retry: Some(version), ..
                    } => match bounds.stop(would_hold).await? {
                        Some(Stop::Cap) => console.line(format!("{slug}: not retried, no place free")),
                        Some(stop) => {
                            stopped = Some((stop, place));
                            break;
                        }
                        None if dry_run => {
                            console.line(format!("{slug}: would queue again"));
                            would_hold += 1;
                        }
                        None => {
                            retry(version).await?;
                            console.line(format!("{slug}: queued again"));
                        }
                    },
                    now => console.line(format!("{slug}: {}", skipped(&now))),
                }
                continue;
            }
            Held::Failed { reason, .. } => {
                console.line(format!("{slug}: failed: {reason}"));
                continue;
            }
            now => {
                console.line(format!("{slug}: {}", skipped(&now)));
                continue;
            }
        }
        if limit.is_some_and(|limit| added >= limit) {
            break;
        }
        if let Some(stop) = bounds.stop(would_hold).await? {
            stopped = Some((stop, place));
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
                would_hold += 1;
            }
            Ok(None) => {
                wait_for(&slugs, max_inflight, 0, &bounds, &*throttle, console).await?;
                // The wait may have been long: a takedown, a lookup or an operator may have come.
                let now = held(&repo).await?;
                if !matches!(now, Held::Waiting) {
                    console.line(format!("{slug}: {}", skipped(&now)));
                    continue;
                }
                // ponytail: a lookup between this count and the insert puts the cap one over; a
                // lock around both, shared with every writer of libraries, if that ever matters.
                if let Some(stop) = bounds.stop(0).await? {
                    stopped = Some((stop, place));
                    break;
                }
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
    if let Some((stop, place)) = stopped {
        if matches!(stop, Stop::Time) && !dry_run {
            wait_for(&slugs, 1, DRAIN_SECONDS, &bounds, &*throttle, console).await?;
        }
        print_stopped(stop, &entries[place..], added, retry_failed, console).await?;
    }
    let verb = if dry_run { "would be added" } else { "added" };
    console.line(format!("{added} {verb}, {failed} failed, {deferred} deferred."));
    Ok(())
}

/// Print the seed list's entries that no longer hold on their host. Changes nothing.
#[command("seed:check")]
pub async fn check(
    /// The seed list (default: `SEED_FILE`, else the committed list this build holds).
    #[arg(long)]
    file: Option<String>,
    console: &mut Console,
) -> laravel::Result<()> {
    if OnDemand::current().github_token.is_empty() {
        return Err(laravel::Error::msg("set GITHUB_TOKEN"));
    }
    let entries = load(list_file(file).as_deref())?;
    let (mut rows, mut stale, mut unchecked) = (Vec::new(), 0, 0);
    for (place, entry) in entries.iter().enumerate() {
        if place > 0 {
            task::sleep(host::SURVEY_PAUSE).await;
        }
        let found = match host::survey(&repo(entry)?.url).await {
            Ok(meta) => {
                let found = changes(entry, meta);
                stale += usize::from(!found.is_empty());
                found
            }
            Err(error) => {
                unchecked += 1;
                vec![format!("not checked: {error}")]
            }
        };
        rows.extend(found.into_iter().map(|change| [entry.repo.clone(), change]));
    }
    if !rows.is_empty() {
        console.table(["Repository", "Change"], rows);
    }
    let mut summary = format!("{} entries, {stale} stale", entries.len());
    if unchecked > 0 {
        summary.push_str(&format!(", {unchecked} not checked"));
    }
    console.line(format!("{summary}."));
    match stale + unchecked {
        0 => Ok(()),
        _ => Err(laravel::Error::msg("the seed list needs attention")),
    }
}

/// How the repository differs from what the list records of it.
fn changes(entry: &Entry, meta: Option<RepoMeta>) -> Vec<String> {
    let Some(meta) = meta else {
        return vec!["not found".to_owned()];
    };
    let mut changes = Vec::new();
    if let Some(name) = meta.full_name.map(|name| name.to_ascii_lowercase())
        && name != entry.repo
    {
        changes.push(format!("renamed to {name}"));
    }
    if meta.private {
        changes.push("not public".to_owned());
    }
    if meta.archived {
        changes.push("archived".to_owned());
    }
    let license = meta.license.as_deref().unwrap_or("none");
    if license::known(license) != license::known(&entry.license) {
        changes.push(format!("licence {} is now {license}", entry.license));
    }
    let stars = meta.stars.unwrap_or(0);
    if stars < MIN_STARS {
        changes.push(format!("{stars} stars"));
    }
    changes
}

fn skipped(held: &Held) -> &'static str {
    match held {
        Held::Withdrawn => "skipped (withdrawn)",
        _ => "skipped (exists)",
    }
}

/// `rest` starts at the first entry not looked at.
async fn print_stopped(
    stop: Stop,
    rest: &[Entry],
    added: usize,
    retry_failed: bool,
    console: &mut Console,
) -> laravel::Result<()> {
    let (mut waiting, mut unretried) = (0, 0);
    for entry in rest {
        match held(&repo(entry)?).await? {
            Held::Waiting => waiting += 1,
            Held::Failed { retry: Some(_), .. } if retry_failed => unretried += 1,
            _ => {}
        }
    }
    let retries =
        (unretried > 0).then(|| format!("{unretried} failed runs still to retry, run it again with --retry-failed"));
    console.line(match (stop, retries) {
        (Stop::Time, None) => {
            format!("stopped at the time limit: {added} added, {waiting} waiting; run it again to go on")
        }
        (Stop::Time, Some(retries)) => {
            let waiting = match waiting {
                0 => String::new(),
                _ => format!("{waiting} waiting, "),
            };
            format!("stopped at the time limit: {added} added, {waiting}{retries}")
        }
        (Stop::Size { held, limit }, retries) => {
            let retries = retries.map(|retries| format!("; {retries}")).unwrap_or_default();
            format!("stopped at the size limit: {held} of {limit} bytes{retries}")
        }
        (Stop::Cap, _) => format!("stopped at the cap: {added} added, {waiting} waiting"),
    });
    Ok(())
}

/// `--file`, else `SEED_FILE`; `None` is the committed list.
pub(super) fn list_file(option: Option<String>) -> Option<String> {
    option.or_else(|| Some(Seed::current().file).filter(|file| !file.is_empty()))
}

/// The list's entries, of `path` or the committed list. The count, the quotas and the star floor are
/// the committed list's own rules, not a command's: any list of valid entries may be seeded.
pub(super) fn load(path: Option<&str>) -> laravel::Result<Vec<Entry>> {
    let name = path.unwrap_or("the committed list");
    let invalid = |problems: &[Problem]| laravel::Error::msg(format!("{name} is not a valid seed list: {problems:?}"));
    let json = match path {
        Some(path) => std::fs::read(path)
            .map_err(|error| laravel::Error::msg(format!("cannot read {path}: {error}")))?
            .into(),
        None => Cow::Borrowed(COMMITTED),
    };
    let list = list::parse(&json).map_err(|problems| invalid(&problems))?;
    let any_count = Expect {
        total: list.entries.len(),
        quotas: Default::default(),
    };
    let mut problems = list::check(&list, any_count);
    problems.retain(|problem| !matches!(problem, Problem::OverQuota { .. } | Problem::TooFewStars { .. }));
    match problems.is_empty() {
        true => Ok(list.entries),
        false => Err(invalid(&problems)),
    }
}

/// `count` entries, each registry's share of them (largest remainders) spread evenly through its
/// own, in list order; all of them when the list holds no more. One stride over the whole list
/// would keep step with its interleaving and miss registries.
fn spread(entries: Vec<Entry>, count: Option<usize>) -> Vec<Entry> {
    let total = entries.len();
    let Some(count) = count.filter(|count| *count < total) else {
        return entries;
    };
    let mut groups = BTreeMap::<_, Vec<usize>>::new();
    for (place, entry) in entries.iter().enumerate() {
        groups.entry(entry.registry()).or_default().push(place);
    }
    let mut shares: Vec<_> = groups
        .values()
        .map(|places| (places.len() * count / total, places))
        .collect();
    let left = count - shares.iter().map(|(share, _)| share).sum::<usize>();
    shares.sort_by_key(|(_, places)| Reverse(places.len() * count % total));
    for (share, _) in shares.iter_mut().take(left) {
        *share += 1;
    }
    let wanted: HashSet<usize> = shares
        .into_iter()
        .flat_map(|(share, places)| (0..share).map(move |index| places[index * places.len() / share]))
        .collect();
    entries
        .into_iter()
        .enumerate()
        .filter(|(place, _)| wanted.contains(place))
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

/// Wait while `limit` or more of the list's runs are in flight, but not past `grace` seconds after
/// the time limit.
async fn wait_for(
    slugs: &[String],
    limit: u64,
    grace: u64,
    bounds: &Bounds,
    throttle: &dyn Throttle,
    console: &mut Console,
) -> laravel::Result<()> {
    let until = bounds.max_seconds.map(|max| max.saturating_add(grace));
    for wait in 0.. {
        let flying = in_flight(slugs).await?.len();
        let seconds = bounds.seconds();
        if (flying as u64) < limit || until.is_some_and(|until| seconds >= until) {
            break;
        }
        if wait % WAITS_PER_NOTICE == 0 {
            console.line(format!("waiting for {flying} runs ({} min)", seconds / 60));
        }
        throttle.wait().await;
    }
    Ok(())
}

/// What the version's last finalized run left unread for its format, as `, thin: 3 .org files not
/// read`; empty when it read everything.
async fn unread(version_id: u64) -> laravel::Result<String> {
    let run = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version_id) & IndexRun::stage.eq("finalized"))
        .order_by(IndexRun::id.desc())
        .first()
        .await?;
    let formats: Vec<String> = run
        .iter()
        .filter_map(|run| run.stats.as_ref()?.get("skipped_formats")?.as_object())
        .flatten()
        .map(|(extension, count)| format!("{count} .{extension}"))
        .collect();
    Ok(match formats.is_empty() {
        true => String::new(),
        false => format!(", thin: {} files not read", formats.join(", ")),
    })
}

async fn print_report(entries: &[Entry], console: &mut Console) -> laravel::Result<()> {
    let [mut served, mut indexing, mut queued, mut waiting, mut withdrawn] = [0; 5];
    let (mut failures, mut thin) = (Vec::new(), Vec::new());
    for entry in entries {
        let repo = repo(entry)?;
        let slug = &repo.slug;
        let line = match held(&repo).await? {
            Held::Served {
                version,
                snippets,
                fallback,
            } => {
                served += 1;
                let mark = if fallback { ", fallback" } else { "" };
                if fallback || snippets < THIN_SNIPPETS {
                    let unread = unread(version).await?;
                    thin.push(format!("  {slug} ({snippets} snippets{mark}){unread}"));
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
    if waiting > 0 {
        console.line("A waiting entry is not a library yet: why an entry was not added is not stored; --dry-run says.");
    }
    for (heading, lines) in [("Failed:", failures), ("Thin:", thin)] {
        if !lines.is_empty() {
            console.line(format!("{heading}\n{}", lines.join("\n")));
        }
    }
    Ok(())
}
