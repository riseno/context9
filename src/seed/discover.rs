//! Weekly discovery: the popular repositories the catalogue lacks become `catalogue_candidates`,
//! which [`drain`] queues while every [`guard`] passes. The filters are those of
//! `scripts/seed-candidates.py --top`.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use laravel::db;
use laravel::model::update;
use laravel::process;
use laravel::task;
use laravel::time::{Dates, Span, Timestamp, ToSpan};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalogue::packages;
use crate::config::catalogue::Catalogue;
use crate::config::limits::Limits;
use crate::config::refresh::Refresh;
use crate::config::seed::Seed;
use crate::feeds::{self, heads};
use crate::ingest::host::{self, RateLimited};
use crate::ingest::{self, license, register};
use crate::models::{
    Candidate, CandidateStatus, FeedCursor, Library, LibraryVersion, Takedown, VersionState, takedown,
};
use crate::seed::list::{EXCLUDED_NAMES, Entry};
use crate::seed::queue;
use crate::seed::rankings::{self, PageCursor, Ranked, RegistryRank, Rows, WEIGHTS};

/// Repositories asked about in one GraphQL call.
const BATCH: usize = 40;
/// Failures in a row after which GitHub is taken to be down: enough to halve a whole batch down to
/// the one repository it cannot answer for.
const MAX_QUERY_FAILURES: u32 = 10;
// ponytail: this many candidates at the head of the queue that GitHub refuses for good would hold it;
// count their failures in a column and skip them if that ever happens.
const MAX_LOOKUP_FAILURES: u32 = 5;
const UNANSWERED: &str = "GitHub did not answer";
const MIN_STARS: i64 = 100;
const MIN_README_BYTES: i64 = 1500;
const RETRY_DAYS: i64 = 30;
/// A stored ranking older than this belongs to an earlier week's run.
const RESUME_DAYS: i64 = 6;
const DRY_PAGES: u64 = 3;
const REPORT: &str = "report:discover";
/// When a discovery last read every ranking to its end, last began, and last counted for quiet.
const COMPLETED: &str = "completed:discover";
const ATTEMPTED: &str = "attempt:discover";
const QUIET: &str = "quiet:discover";
/// How a candidate's reason begins when GitHub calls its repository something else now.
pub(crate) const RENAMED: &str = "renamed to ";
pub(crate) const REGISTERED: &str = "already registered as ";
/// The long list's hand table, built in: the image need not ship the file.
const EXCLUDED: &str = include_str!("../../seed/EXCLUDED.md");
/// Type stubs for other projects' packages, and applications the registries also carry.
const NOT_A_REPO: [&str; 7] = [
    "definitelytyped/definitelytyped",
    "alacritty/alacritty",
    "niri-wm/niri",
    "spyder-ide/spyder",
    "sxyazi/yazi",
    "thonny/thonny",
    "wahdalo/tiktok-facebook-reuploader",
];
const FIELDS: &str = "nameWithOwner stargazerCount isArchived isFork isPrivate isDisabled description \
    licenseInfo { spdxId } repositoryTopics(first: 20) { nodes { topic { name } } } \
    root: object(expression: \"HEAD:\") { ... on Tree { entries { name type } } }";

/// What one discovery did.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Report {
    /// The repositories that became candidates; in a dry run, those that would.
    pub added: Vec<String>,
    /// `(repository, why it is no candidate)`.
    pub skipped: Vec<(String, String)>,
    pub tokens_week: u64,
    pub tokens_budget: u64,
    /// Why the drain would queue nothing now, or why nothing was looked for.
    pub stopped: Option<String>,
    /// Registries whose ranking came back empty or cut short, so that nothing was marked quiet.
    pub short_rankings: Vec<String>,
    /// Why nothing was marked quiet though every ranking was whole.
    pub unmarked: Option<String>,
}

/// Fills `catalogue_candidates` from every registry's ranking. A ranking that fails, or a run that
/// stops, keeps what was read, so the next goes on from there. A dry run reads the first pages and
/// writes no row.
pub async fn discover(dry_run: bool) -> laravel::Result<Report> {
    run(None, dry_run).await
}

/// The scheduled discovery, asked hourly so that a week the machine slept through is made up: it
/// runs when the last completed one is over 7 days old and the last attempt over 6 hours, long
/// before what an interrupted one stored is too old to resume. `None` when it is not yet due.
pub async fn discover_due() -> laravel::Result<Option<Report>> {
    if stamped_within(COMPLETED, 7.days()).await? || stamped_within(ATTEMPTED, 6.hours()).await? {
        return Ok(None);
    }
    discover(false).await.map(Some)
}

/// Whether the `feed_cursors` row `feed` was written less than `span` ago.
async fn stamped_within(feed: &str, span: Span) -> laravel::Result<bool> {
    let since = laravel::now().minus(span).timestamp();
    let row = FeedCursor::first_where(FeedCursor::feed.eq(feed)).await?;
    Ok(row.is_some_and(|row| row.updated_at > since))
}

/// [`discover`], of one registry's ranking when `only` names it.
pub(crate) async fn run(only: Option<&str>, dry_run: bool) -> laravel::Result<Report> {
    let config = Catalogue::current();
    let registries: Vec<(&str, u32)> = WEIGHTS
        .into_iter()
        .filter(|(registry, _)| only.is_none_or(|only| only == *registry))
        .collect();
    if registries.is_empty() {
        return Err(laravel::Error::msg(format!(
            "no ranking for registry `{}`",
            only.unwrap_or_default()
        )));
    }
    let mut report = Report {
        tokens_budget: config.weekly_tokens,
        ..Report::default()
    };
    if !config.discover && !dry_run {
        report.stopped = Some("CATALOGUE_DISCOVER is off".to_owned());
        return Ok(report);
    }

    // A run of the whole list, which is what the schedule waits on.
    let full_run = only.is_none() && !dry_run;
    if full_run {
        feeds::store_cursor(ATTEMPTED, None, None).await?;
    }

    // A dry run reads this many of each registry in all, not of each of its rankings.
    let (pages, reads) = match dry_run {
        true => (config.depth_pages.min(DRY_PAGES), DRY_PAGES),
        false => (config.depth_pages, u64::MAX),
    };
    let pages = u32::try_from(pages).unwrap_or(u32::MAX);
    let excluded = hand_exclusions();
    let mut per_registry: Vec<(&str, Rows)> = Vec::new();
    let mut unfinished = Vec::new();
    for &(registry, _) in &registries {
        let feed = format!("discover:{registry}");
        let mut cursor = match dry_run {
            true => PageCursor::default(),
            false => resume(&feed).await?,
        };
        for _ in 0..reads {
            match cursor.read_page(registry, pages).await {
                Ok(true) if !dry_run => {
                    feeds::store_cursor(&feed, Some(&serde_json::to_string(&cursor)?), None).await?;
                }
                Ok(true) => {}
                Ok(false) => break,
                // The rows read still rank, and the other registries are read.
                Err(error) => {
                    laravel::report(error);
                    unfinished.push(registry);
                    break;
                }
            }
        }
        let mut rows = cursor.ranked(registry);
        rows.retain(|(_, package, _)| !excluded.contains(&(registry.to_owned(), package.to_lowercase())));
        if unfinished.contains(&registry) || rows.is_empty() || cursor.short(pages) {
            report.short_rankings.push(registry.to_owned());
        }
        per_registry.push((registry, rows));
    }

    // One registry's places, spread as far apart as its weight puts them in the full list.
    let spread = only.map_or(1.0, |_| 100.0 / f64::from(registries[0].1));
    let ranked = rankings::interleave(per_registry);
    let places: HashMap<String, f64> = (1u32..)
        .zip(&ranked)
        .map(|(place, ranked)| (ranked.repo.clone(), f64::from(place)))
        .collect();
    if !dry_run {
        hold_renamed().await?;
    }
    judge(ranked, spread, only.is_some(), dry_run, &mut report).await?;

    report.tokens_week = week_tokens().await?;
    report.stopped = guard(1).await?;
    // Absence from less than the whole list means nothing.
    let mut whole = only.is_none() && report.short_rankings.is_empty();
    // Nor does absence from a list that ends inside the places a library may rank at.
    if whole && let Some(inside) = inside(&config).filter(|&inside| (places.len() as f64) < inside) {
        whole = false;
        report.unmarked = Some(format!(
            "the ranking holds {} repositories and {inside} are inside it; raise CATALOGUE_DEPTH_PAGES",
            places.len()
        ));
    }
    if !dry_run {
        // While a ranking fails, each keeps what it read, so that a run of this week reads only the rest.
        if unfinished.is_empty() {
            for (registry, _) in &registries {
                let feed = format!("discover:{registry}");
                db::query!("DELETE FROM feed_cursors WHERE feed = {feed}")
                    .delete()
                    .await?;
            }
        }
        feeds::store_cursor(REPORT, Some(&serde_json::to_string(&report)?), None).await?;
        if whole {
            mark_quiet(&places, false).await?;
        }
        if full_run && unfinished.is_empty() {
            feeds::store_cursor(COMPLETED, None, None).await?;
        }
    }
    Ok(report)
}

/// The report of the last discovery that wrote one, and when.
pub async fn last_report() -> laravel::Result<Option<(Timestamp, Report)>> {
    let Some(row) = FeedCursor::first_where(FeedCursor::feed.eq(REPORT)).await? else {
        return Ok(None);
    };
    let report = serde_json::from_str(row.cursor.as_deref().unwrap_or_default())?;
    Ok(Some((row.updated_at, report)))
}

/// The ranking a run of this week stored, to go on from.
async fn resume(feed: &str) -> laravel::Result<PageCursor> {
    let since = laravel::now().minus(RESUME_DAYS.days()).timestamp();
    let row = FeedCursor::first_where(FeedCursor::feed.eq(feed)).await?;
    Ok(row
        .filter(|row| row.updated_at > since)
        .and_then(|row| serde_json::from_str(&row.cursor?).ok())
        .unwrap_or_default())
}

/// `(registry, package)` of each row of EXCLUDED.md's hand-written table.
fn hand_exclusions() -> HashSet<(String, String)> {
    static ROW: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\| `([^`]+)` \| (\w+) \|").expect("a valid pattern"));
    let hand = EXCLUDED.split("## Removed by the filters").next().unwrap_or_default();
    ROW.captures_iter(hand)
        .map(|row| (row[2].to_owned(), row[1].to_lowercase()))
        .collect()
}

/// Hands out `items` in batches of `size` to ask GitHub about, halving one it cannot answer until only
/// the repository at fault goes without. A rate limit is the caller's error.
pub(crate) struct Batches<'a, T> {
    pending: Vec<&'a [T]>,
    failures: u32,
    calls: u64,
}

impl<'a, T> Batches<'a, T> {
    pub(crate) fn new(items: &'a [T], size: usize) -> Self {
        Batches {
            pending: items.chunks(size).rev().collect(),
            failures: 0,
            calls: 0,
        }
    }

    /// The next of the items and what `ask` answered for them; no answer where it failed.
    // `AsyncFn` would make the callers' futures not `Send` enough for a console command.
    pub(crate) async fn next<A, F: Future<Output = laravel::Result<A>>>(
        &mut self,
        ask: impl Fn(&'a [T]) -> F,
    ) -> laravel::Result<Option<(&'a [T], Option<A>)>> {
        while let Some(batch) = self.pending.pop() {
            if self.failures >= MAX_QUERY_FAILURES {
                return Ok(Some((batch, None)));
            }
            if self.calls > 0 {
                task::sleep(host::SURVEY_PAUSE).await;
            }
            self.calls += 1;
            match ask(batch).await {
                Ok(answer) => {
                    self.failures = 0;
                    return Ok(Some((batch, Some(answer))));
                }
                Err(error) if error.is::<RateLimited>() => return Err(error),
                Err(error) => {
                    laravel::report(error);
                    self.failures += 1;
                    if batch.len() == 1 {
                        return Ok(Some((batch, None)));
                    }
                    let (first, second) = batch.split_at(batch.len() / 2);
                    self.pending.extend([second, first]);
                }
            }
        }
        Ok(None)
    }
}

/// What GitHub calls each `(library ID, owner/name)` now.
async fn current_names(batch: &[(String, String)]) -> laravel::Result<Value> {
    let selections: Vec<String> = batch
        .iter()
        .enumerate()
        .map(|(index, (_, repo))| selection(index, repo, "nameWithOwner"))
        .collect();
    heads::ask(&selections, false).await
}

/// Catalogued GitHub libraries that GitHub calls something else now are held under that name: a
/// row that says the library has it keeps it from being found or drained, and lets its rank count
/// for the library.
async fn hold_renamed() -> laravel::Result<()> {
    let libraries: Vec<(String, String)> = db::query!(
        "SELECT slug, repo_url FROM libraries
         WHERE kind = 'git' AND lower(repo_url) LIKE 'https://github.com/%'
         ORDER BY id"
    )
    .select()
    .await?
    .iter()
    .map(|row| Ok((row.try_get("slug")?, row.try_get("repo_url")?)))
    .collect::<laravel::Result<_>>()?;
    let libraries: Vec<(String, String)> = libraries
        .into_iter()
        .filter_map(|(slug, url)| {
            let (owner, name) = host::owner_and_name(&url)?;
            Some((slug, format!("{owner}/{name}").to_lowercase()))
        })
        .collect();

    let mut batches = Batches::new(&libraries, BATCH);
    while let Some((batch, answer)) = batches.next(current_names).await? {
        // What got no answer keeps the row an earlier run gave it.
        let Some(answer) = answer else {
            continue;
        };
        for (index, (library, repo)) in batch.iter().enumerate() {
            let Some(name) = answer["data"][format!("r{index}")]["nameWithOwner"]
                .as_str()
                .map(str::to_lowercase)
                .filter(|name| name != repo)
            else {
                continue;
            };
            let reason = match withdrawn(repo).await? {
                true => takedown::REASON.to_owned(),
                false => format!("{REGISTERED}{library}"),
            };
            hold(&name, &reason).await?;
        }
    }
    Ok(())
}

/// Skips `repo` for a `reason` found under another of its names, unless it is already queued.
async fn hold(repo: &str, reason: &str) -> laravel::Result<()> {
    let now = laravel::now();
    let retry_after = now.clone().plus(RETRY_DAYS.days()).timestamp();
    let now = now.timestamp();
    db::query!(
        "INSERT INTO catalogue_candidates
             (repo, registries, license, stars, sort_key, status, reason, decided_at, retry_after)
         VALUES ({repo}, '[]', '', 0, 0, 'skipped', {reason}, {now}, {retry_after})
         ON CONFLICT (repo) DO UPDATE SET status = excluded.status, reason = excluded.reason,
             decided_at = excluded.decided_at, retry_after = excluded.retry_after
         WHERE catalogue_candidates.status <> 'queued'"
    )
    .insert()
    .await?;
    Ok(())
}

/// A repository still to be asked about, and its place in the list.
struct Unknown {
    ranked: Ranked,
    place: f64,
}

/// Asks GitHub about the repositories that are neither libraries nor decided candidates, and
/// stores each batch's verdicts before the next. A found candidate takes its new place, unless
/// the list is `partial`: one registry's says less than the whole.
async fn judge(
    ranked: Vec<Ranked>,
    spread: f64,
    partial: bool,
    dry_run: bool,
    report: &mut Report,
) -> laravel::Result<()> {
    let slugs: HashSet<String> = db::query!("SELECT slug FROM libraries")
        .select()
        .await?
        .iter()
        .map(|row| row.try_get("slug"))
        .collect::<Result<_, _>>()?;
    let now = laravel::now().timestamp();
    // Whether each candidate is found; the value is absent for one that may be asked about again.
    let mut decided: HashMap<String, bool> = Candidate::query()
        .get()
        .await?
        .into_iter()
        .filter(|candidate| {
            candidate.status != CandidateStatus::Skipped || candidate.retry_after.is_some_and(|after| after > now)
        })
        .map(|candidate| (candidate.repo, candidate.status == CandidateStatus::Found))
        .collect();

    let mut unknown = Vec::new();
    for (position, ranked) in (1u32..).zip(ranked) {
        let place = f64::from(position) * spread;
        match decided.get(&ranked.repo) {
            Some(true) if !partial && !dry_run => {
                let registries = serde_json::to_value(&ranked.registries)?;
                db::query!(
                    "UPDATE catalogue_candidates SET sort_key = {place}, registries = {registries}
                     WHERE repo = {ranked.repo} AND status = 'found'"
                )
                .update()
                .await?;
            }
            Some(_) => {}
            None if slug(&ranked.repo).is_some_and(|slug| !slugs.contains(&slug)) => {
                unknown.push(Unknown { ranked, place });
            }
            None => {}
        }
    }

    let mut batches = Batches::new(&unknown, BATCH);
    while let Some((batch, answers)) = batches.next(|batch| ask(batch, dry_run)).await? {
        let Some(answers) = answers else {
            report.skipped.extend(
                batch
                    .iter()
                    .map(|unknown| (unknown.ranked.repo.clone(), UNANSWERED.to_owned())),
            );
            continue;
        };
        for (Unknown { ranked, place }, answer) in batch.iter().zip(answers) {
            // What GitHub could not read is asked about again by the next run.
            let Some((meta, verdict)) = answer else {
                continue;
            };
            let mut repo = ranked.repo.clone();
            let mut verdict = verdict.map(str::to_owned);
            // A takedown may name the repository as it was called before.
            let mut taken_down = withdrawn(&repo).await?;
            if let Some(name) = meta["nameWithOwner"].as_str().map(str::to_lowercase)
                && name != repo
            {
                let registered = slug(&name).filter(|slug| slugs.contains(slug));
                let renamed = match &registered {
                    Some(slug) => format!("{REGISTERED}{slug}"),
                    None => format!("{RENAMED}{name}"),
                };
                store(&repo, ranked, &meta, *place, Some(&renamed), dry_run, report).await?;
                decided.insert(repo, false);
                if registered.is_some() || decided.contains_key(&name) {
                    // The new name was decided before anyone knew it was taken down.
                    if taken_down && !dry_run {
                        hold(&name, takedown::REASON).await?;
                    }
                    continue;
                }
                repo = name;
            }
            if decided.contains_key(&repo) {
                continue;
            }
            taken_down |= withdrawn(&repo).await?;
            if taken_down {
                verdict = Some(takedown::REASON.to_owned());
            }
            store(&repo, ranked, &meta, *place, verdict.as_deref(), dry_run, report).await?;
            decided.insert(repo, false);
        }
    }
    Ok(())
}

/// Whether a takedown names an earlier name of `repo`, one a candidate row says it was renamed from.
async fn withdrawn_before(repo: &str) -> laravel::Result<bool> {
    let renamed = format!("{RENAMED}{repo}");
    let rows = db::query!("SELECT repo FROM catalogue_candidates WHERE reason = {renamed}")
        .select()
        .await?;
    for row in &rows {
        if withdrawn(&row.try_get::<String>("repo")?).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The library ID the repository would have; `None` for a name none can have.
fn slug(repo: &str) -> Option<String> {
    register::parse_repo(repo).ok().map(|repo| repo.slug)
}

async fn withdrawn(repo: &str) -> laravel::Result<bool> {
    match slug(repo) {
        Some(slug) => Takedown::covers(&slug, &format!("https://github.com/{repo}")).await,
        None => Ok(false),
    }
}

/// Records one verdict: found without a `reason`, else skipped and asked about again in
/// [`RETRY_DAYS`].
async fn store(
    repo: &str,
    ranked: &Ranked,
    meta: &Value,
    place: f64,
    reason: Option<&str>,
    dry_run: bool,
    report: &mut Report,
) -> laravel::Result<()> {
    match reason {
        Some(reason) => report.skipped.push((repo.to_owned(), reason.to_owned())),
        None => report.added.push(repo.to_owned()),
    }
    if dry_run {
        return Ok(());
    }
    let registries = serde_json::to_value(&ranked.registries)?;
    let license = meta["licenseInfo"]["spdxId"]
        .as_str()
        .and_then(license::known)
        .unwrap_or_default();
    let stars = meta["stargazerCount"].as_i64().unwrap_or_default();
    let status = match reason {
        Some(_) => "skipped",
        None => "found",
    };
    let now = laravel::now();
    let retry_after = reason.map(|_| now.clone().plus(RETRY_DAYS.days()).timestamp());
    let now = now.timestamp();
    db::query!(
        "INSERT INTO catalogue_candidates
             (repo, registries, license, stars, sort_key, status, reason, decided_at, retry_after)
         VALUES ({repo}, {registries}, {license}, {stars}, {place}, {status}, {reason}, {now}, {retry_after})
         ON CONFLICT (repo) DO UPDATE SET registries = excluded.registries, license = excluded.license,
             stars = excluded.stars, sort_key = excluded.sort_key, status = excluded.status,
             reason = excluded.reason, decided_at = excluded.decided_at, retry_after = excluded.retry_after"
    )
    .insert()
    .await?;
    Ok(())
}

/// Each repository's metadata and why it is left out; `None` where GitHub gave no answer. A
/// repository with no documentation folder is asked for its README's size in a second call.
async fn ask(batch: &[Unknown], dry_run: bool) -> laravel::Result<Vec<Option<(Value, Option<&'static str>)>>> {
    let selections: Vec<String> = batch
        .iter()
        .enumerate()
        .map(|(index, unknown)| selection(index, &unknown.ranked.repo, FIELDS))
        .collect();
    let answer = heads::ask(&selections, dry_run).await?;
    let errors = answer["errors"].as_array().map(Vec::as_slice).unwrap_or_default();

    let mut answers = Vec::with_capacity(batch.len());
    let mut readmes = Vec::new();
    for (index, unknown) in batch.iter().enumerate() {
        let alias = format!("r{index}");
        let meta = answer["data"][&alias].clone();
        let error = errors.iter().find(|error| error["path"][0] == alias.as_str());
        answers.push(match error {
            Some(error) if error["type"] == "NOT_FOUND" => Some((Value::Null, Some("repository not found"))),
            Some(_) => None,
            None if meta.is_null() => None,
            None => {
                let verdict = unlisted(&meta);
                let entries = meta["root"]["entries"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if verdict.is_some() || has_docs_folder(entries) {
                    Some((meta, verdict))
                } else {
                    let files = readme_sizes(entries);
                    if !files.is_empty() {
                        readmes.push((index, selection(readmes.len(), &unknown.ranked.repo, &files)));
                    }
                    Some((meta, Some("no docs")))
                }
            }
        });
    }

    if !readmes.is_empty() {
        task::sleep(host::SURVEY_PAUSE).await;
        let selections: Vec<String> = readmes.iter().map(|(_, selection)| selection.clone()).collect();
        let sizes = heads::ask(&selections, dry_run).await?;
        for (place, (index, _)) in readmes.iter().enumerate() {
            let long = sizes["data"][format!("r{place}")].as_object().is_some_and(|files| {
                files
                    .values()
                    .any(|file| file["byteSize"].as_i64().unwrap_or_default() >= MIN_README_BYTES)
            });
            if long && let Some((_, verdict)) = &mut answers[*index] {
                *verdict = None;
            }
        }
    }
    Ok(answers)
}

fn lowercase_name(entry: &Value) -> String {
    entry["name"].as_str().unwrap_or_default().to_lowercase()
}

fn has_docs_folder(entries: &[Value]) -> bool {
    entries
        .iter()
        .any(|entry| entry["type"] == "tree" && ingest::git::DOC_DIRECTORIES.contains(&lowercase_name(entry).as_str()))
}

/// The fields that ask for the size of each README in a root folder; empty without one.
fn readme_sizes(entries: &[Value]) -> String {
    let fields: Vec<String> = entries
        .iter()
        .filter(|entry| entry["type"] == "blob" && lowercase_name(entry).starts_with("readme"))
        .enumerate()
        .map(|(place, entry)| {
            let path = Value::from(format!("HEAD:{}", entry["name"].as_str().unwrap_or_default()));
            format!("m{place}: object(expression: {path}) {{ ... on Blob {{ byteSize }} }}")
        })
        .collect();
    fields.join(" ")
}

/// One repository's part of a query, under the alias `r{index}`.
fn selection(index: usize, repo: &str, fields: &str) -> String {
    let (owner, name) = repo.split_once('/').unwrap_or_default();
    format!(
        "r{index}: repository(owner: {}, name: {}) {{ {fields} }}",
        Value::from(owner),
        Value::from(name),
    )
}

/// Why the metadata rules a repository out, its documentation aside.
fn unlisted(meta: &Value) -> Option<&'static str> {
    static NOT_A_LIBRARY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(^|-)(awesome|tutorials?|course|interview|roadmap|cheatsheet|boilerplate)($|-)")
            .expect("a valid pattern")
    });
    static A_LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(awesome|curated) list\b").expect("a valid pattern"));
    let is = |field: &str| meta[field].as_bool().unwrap_or(false);
    let full_name = meta["nameWithOwner"].as_str().unwrap_or_default().to_lowercase();
    let name = full_name.split_once('/').map_or("", |(_, name)| name);
    let topics = meta["repositoryTopics"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|node| node["topic"]["name"].as_str());
    let excluded = EXCLUDED_NAMES.iter().any(|pattern| match pattern.strip_prefix('*') {
        Some(suffix) => name.ends_with(suffix),
        None => name.starts_with(pattern.trim_end_matches('*')),
    });
    let description = meta["description"].as_str().unwrap_or_default().to_lowercase();

    if is("isPrivate") || is("isArchived") || is("isDisabled") {
        Some("archived or private")
    } else if is("isFork") {
        Some("a fork")
    } else if meta["stargazerCount"].as_i64().unwrap_or_default() < MIN_STARS {
        Some("too few stars")
    } else if meta["licenseInfo"]["spdxId"]
        .as_str()
        .and_then(license::known)
        .is_none()
    {
        Some("licence not indexed")
    } else if NOT_A_REPO.contains(&full_name.as_str())
        || excluded
        || std::iter::once(name)
            .chain(topics)
            .any(|word| NOT_A_LIBRARY.is_match(word))
        || A_LIST.is_match(&description)
    {
        Some("not a library")
    } else {
        None
    }
}

/// Why `would_add` more libraries may not be queued: the first guard that fails.
pub async fn guard(would_add: u64) -> laravel::Result<Option<String>> {
    let config = Catalogue::current();
    let seed = Seed::current();

    let cap = Limits::current().library_cap;
    if cap > 0 {
        let places = cap.saturating_sub(seed.reserve);
        let held = Library::counted().await?;
        if held.saturating_add(would_add) > places {
            return Ok(Some(format!("LIBRARY_CAP: {held} of {places} places are held")));
        }
    }
    if seed.max_db_bytes > 0 {
        let held = queue::db_bytes().await?;
        if held >= seed.max_db_bytes {
            let limit = seed.max_db_bytes;
            return Ok(Some(format!(
                "SEED_MAX_DB_BYTES: the database holds {held} of {limit} bytes"
            )));
        }
    }
    let (tokens, budget) = (week_tokens().await?, config.weekly_tokens);
    if tokens >= budget {
        return Ok(Some(format!(
            "CATALOGUE_WEEKLY_TOKENS: {tokens} of {budget} tokens used in seven days"
        )));
    }
    if config.disk_path.is_empty() {
        return Ok(Some("CATALOGUE_DISK_PATH is not set".to_owned()));
    }
    let Some(free) = free_bytes(&config.disk_path).await? else {
        let path = &config.disk_path;
        return Ok(Some(format!("CATALOGUE_DISK_PATH: `df` cannot read {path}")));
    };
    if free < config.min_free_bytes {
        let floor = config.min_free_bytes;
        return Ok(Some(format!(
            "CATALOGUE_MIN_FREE_BYTES: {free} bytes free, {floor} wanted"
        )));
    }
    let since = laravel::now().minus(7.days()).timestamp();
    let queued = Candidate::query()
        .filter(Candidate::status.eq(CandidateStatus::Queued) & Candidate::decided_at.ge(since))
        .count()
        .await?;
    let limit = config.max_per_week;
    if queued.saturating_add(would_add) > limit {
        return Ok(Some(format!(
            "CATALOGUE_MAX_PER_WEEK: {queued} of {limit} were queued in seven days"
        )));
    }
    Ok(None)
}

/// The free bytes of the disk that holds `path`, as `df` counts them.
async fn free_bytes(path: &str) -> laravel::Result<Option<u64>> {
    let result = process::run(["df", "-Pk", path]).await?;
    let row = result.output().lines().nth(1).map(str::to_owned);
    Ok(row
        .filter(|_| result.successful())
        .and_then(|row| row.split_whitespace().nth(3)?.parse::<u64>().ok())
        .map(|kilobytes| kilobytes.saturating_mul(1024)))
}

/// Whether discovery queued the library: it is registered as an operator's, though none chose it.
pub(crate) async fn added(library: &Library) -> laravel::Result<bool> {
    // The reverse of `register::parse_repo`'s ID, for a GitHub repository under a reserved owner too.
    let repo = library.slug.trim_start_matches('/');
    let repo = repo.trim_start_matches("github.com/").replace('~', "/");
    Candidate::query()
        .filter(Candidate::repo.eq(repo) & Candidate::status.eq(CandidateStatus::Queued))
        .exists()
        .await
}

/// The tokens the index runs of the last seven days sent to the embedding provider, refreshes
/// included; a reused vector costs none.
pub async fn week_tokens() -> laravel::Result<u64> {
    let since = laravel::now().minus(7.days()).timestamp();
    Ok(db::query!(
        "SELECT COALESCE(SUM((stats->'embedding'->>'tokens')::bigint), 0)::bigint FROM index_runs WHERE started_at >= {since}"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0)
    .unsigned_abs())
}

/// What one marking did; in a dry run, what it would.
#[derive(Debug, Default)]
pub struct QuietRun {
    /// Libraries that ranked outside the list.
    pub out: u64,
    /// The slugs that became quiet.
    pub quieted: Vec<String>,
}

/// The last place in the list at which a library is still popular enough; `None` without a
/// `LIBRARY_CAP`.
fn inside(config: &Catalogue) -> Option<f64> {
    let cap = Limits::current().library_cap;
    (cap > 0).then(|| config.quiet_factor * cap.saturating_sub(Seed::current().reserve) as f64)
}

/// Counts, for each GitHub library, the discoveries in a row that did not rank it, and marks it
/// quiet after `CATALOGUE_QUIET_RUNS` of them. `ranked_repos` is one whole interleaved list, each
/// repository at its place from 1. A marking within 6 days of the last one does nothing, so that
/// runs by hand do not count as weeks.
pub async fn mark_quiet(ranked_repos: &HashMap<String, f64>, dry_run: bool) -> laravel::Result<QuietRun> {
    let config = Catalogue::current();
    // With no cap there is no target: only a repository that is not listed is outside.
    let inside = inside(&config).unwrap_or(f64::INFINITY);
    let places = places_by_slug(ranked_repos).await?;
    let warm = Refresh::current().warm_queries;
    let now = laravel::now();
    let since = now.minus(30.days()).date();
    let now = now.timestamp();

    db::transaction(async |_| {
        // Two discoveries at once must not both find the last marking long ago.
        db::query!("SELECT pg_advisory_xact_lock(hashtextextended('context9.catalogue.quiet', 0))")
            .statement()
            .await?;
        if !dry_run {
            if stamped_within(QUIET, 6.days()).await? {
                return Ok(QuietRun::default());
            }
            feeds::store_cursor(QUIET, None, None).await?;
        }
        // No other host's repository, and no other kind of source, can be in the list.
        let rows = db::query!(
            "SELECT l.id, l.slug, l.out_of_list_runs, l.quiet_since IS NOT NULL AS quiet,
                    COALESCE((SELECT SUM(q.queries) FROM query_stats q
                              WHERE q.library_id = l.id AND q.day > {since}), 0)::bigint AS queries
             FROM libraries l
             WHERE l.kind = 'git' AND l.state IN ('queued', 'active')
               AND lower(l.repo_url) LIKE 'https://github.com/%'
             ORDER BY l.id"
        )
        .select()
        .await?;
        let mut run = QuietRun::default();
        for row in &rows {
            let slug: String = row.try_get("slug")?;
            let runs: i32 = row.try_get("out_of_list_runs")?;
            let was_quiet: bool = row.try_get("quiet")?;
            let out = places.get(&slug).is_none_or(|&place| place > inside);
            let runs = if out { runs.saturating_add(1) } else { 0 };
            let quiet = out
                && row.try_get::<i64>("queries")? < warm
                && (was_quiet || u64::try_from(runs).unwrap_or_default() >= config.quiet_runs);
            run.out += u64::from(out);
            if quiet && !was_quiet {
                run.quieted.push(slug);
            }
            if !dry_run {
                let id: u64 = row.try_get("id")?;
                db::query!(
                    "UPDATE libraries SET out_of_list_runs = {runs},
                         quiet_since = CASE WHEN {quiet} THEN COALESCE(quiet_since, {now}) END
                     WHERE id = {id}"
                )
                .update()
                .await?;
            }
        }
        Ok(run)
    })
    .await
}

/// Each listed repository's best place, by library ID. Package metadata keeps a renamed
/// repository's old name, so the place also counts for the name its candidate row gives it.
async fn places_by_slug(ranked_repos: &HashMap<String, f64>) -> laravel::Result<HashMap<String, f64>> {
    let (renamed, registered) = (format!("{RENAMED}%"), format!("{REGISTERED}%"));
    let renames = db::query!(
        "SELECT repo, reason FROM catalogue_candidates
         WHERE reason LIKE {renamed} OR reason LIKE {registered}"
    )
    .select()
    .await?;
    let mut names: Vec<(String, f64)> = ranked_repos
        .iter()
        .map(|(repo, &place)| (repo.clone(), place))
        .collect();
    for row in &renames {
        let repo: String = row.try_get("repo")?;
        let Some(&place) = ranked_repos.get(&repo) else {
            continue;
        };
        let reason: String = row.try_get("reason")?;
        // A library ID on GitHub is `/` and the name.
        let name = reason.trim_start_matches(RENAMED).trim_start_matches(REGISTERED);
        names.push((name.trim_start_matches('/').to_owned(), place));
    }
    let mut places = HashMap::new();
    for (name, place) in names {
        if let Some(slug) = slug(&name) {
            let best = places.entry(slug).or_insert(place);
            *best = place.min(*best);
        }
    }
    Ok(places)
}

/// What one tick of the drain did.
#[derive(Debug, Default)]
pub struct DrainRun {
    /// The repositories queued; in a dry run, those that would be.
    pub queued: Vec<String>,
    /// Candidates still found.
    pub waiting: u64,
    /// The guard that stopped the queueing, or that discovery is off.
    pub stopped: Option<String>,
}

/// Queues the best found candidates while fewer than `CATALOGUE_MAX_INFLIGHT` of the queued ones
/// are being indexed and every [`guard`] passes. A dry run writes nothing.
pub async fn drain(dry_run: bool) -> laravel::Result<DrainRun> {
    let config = Catalogue::current();
    let mut run = DrainRun::default();
    if !config.discover && !dry_run {
        run.stopped = Some("CATALOGUE_DISCOVER is off".to_owned());
        return Ok(run);
    }
    if !dry_run {
        start_orphans().await?;
    }
    let mut tried = Tried::default();
    loop {
        // One transaction a candidate, so that a later failure undoes none of the earlier ones.
        let more = db::transaction(async |_| take(&config, dry_run, &mut tried, &mut run).await).await?;
        if !more {
            break;
        }
    }
    let found = Candidate::query()
        .filter(Candidate::status.eq(CandidateStatus::Found))
        .count()
        .await?;
    // A dry run leaves what it would queue as it found it.
    run.waiting = found - if dry_run { run.queued.len() as u64 } else { 0 };
    Ok(run)
}

/// The default versions of queued candidates' libraries that are queued or indexing.
async fn in_flight() -> laravel::Result<Vec<LibraryVersion>> {
    let repos = Candidate::query()
        .filter(Candidate::status.eq(CandidateStatus::Queued))
        .get()
        .await?;
    let slugs: Vec<String> = repos.iter().filter_map(|candidate| slug(&candidate.repo)).collect();
    let libraries = Library::query().filter(Library::slug.is_in(slugs)).get().await?;
    let ids: Vec<u64> = libraries.iter().map(|library| library.id).collect();
    LibraryVersion::query()
        .filter(
            LibraryVersion::library_id.is_in(ids)
                & LibraryVersion::is_default.eq(true)
                & LibraryVersion::state.is_in([VersionState::Queued, VersionState::Indexing]),
        )
        .get()
        .await
}

/// A run is started after the commit that queued its candidate, so a process that stops between
/// the two leaves a version that would hold its in-flight place for ever. Starting again is a
/// no-op while the run is there.
async fn start_orphans() -> laravel::Result<()> {
    for version in in_flight().await? {
        if version.state == VersionState::Queued && version.generation == 0 {
            queue::queue(version.id).await?;
        }
    }
    Ok(())
}

/// What a tick has looked at.
#[derive(Default)]
struct Tried {
    seen: Vec<String>,
    /// Candidates in a row GitHub did not answer for.
    failures: u32,
}

/// Decides the best found candidate not yet tried; `false` when nothing more may be queued.
async fn take(config: &Catalogue, dry_run: bool, tried: &mut Tried, run: &mut DrainRun) -> laravel::Result<bool> {
    // A manual drain beside the scheduled one waits here, so that both count the same places.
    db::query!("SELECT pg_advisory_xact_lock(hashtextextended('context9.catalogue.drain', 0))")
        .statement()
        .await?;
    // What a dry run would queue holds places too, though no row says so.
    let would = if dry_run { run.queued.len() as u64 } else { 0 };
    if in_flight().await?.len() as u64 + would >= config.max_inflight {
        return Ok(false);
    }
    let next = Candidate::query()
        .filter(Candidate::status.eq(CandidateStatus::Found) & Candidate::repo.is_not_in(tried.seen.clone()))
        .order_by(Candidate::sort_key.asc())
        .lock_for_update()
        .skip_locked()
        .first()
        .await?;
    let Some(mut candidate) = next else {
        return Ok(false);
    };
    if let Some(reason) = guard(would + 1).await? {
        run.stopped = Some(reason);
        return Ok(false);
    }
    tried.seen.push(candidate.repo.clone());

    let repo = register::parse_repo(&candidate.repo).map_err(|error| laravel::Error::msg(error.to_string()))?;
    let reason = match queue::held(&repo).await? {
        queue::Held::Withdrawn => Some(takedown::REASON.to_owned()),
        queue::Held::Waiting if withdrawn_before(&candidate.repo).await? => Some(takedown::REASON.to_owned()),
        queue::Held::Waiting => match host::survey(&repo.url).await {
            Ok(meta) => {
                tried.failures = 0;
                let name = meta.as_ref().and_then(|meta| meta.full_name.as_ref());
                match name.map(|name| name.to_lowercase()) {
                    Some(name) if name != candidate.repo => Some(format!("{RENAMED}{name}")),
                    _ => queue::unfit(meta.as_ref()),
                }
            }
            // The candidate stays found for a later tick.
            Err(error) => {
                tried.failures += 1;
                let limited = error.is::<RateLimited>();
                if limited || tried.failures >= MAX_LOOKUP_FAILURES {
                    run.stopped = Some(format!("{UNANSWERED}: {error}"));
                }
                laravel::report(error);
                return Ok(run.stopped.is_none());
            }
        },
        _ => Some(format!("{REGISTERED}{}", repo.slug)),
    };
    let reason = match reason {
        None if !dry_run => db::transaction(async |_| add(&candidate, &repo.slug).await)
            .await
            .err()
            .map(|error| error.to_string()),
        reason => reason,
    };
    if reason.is_none() {
        run.queued.push(candidate.repo.clone());
    }
    if !dry_run {
        // An error's text can be longer than the column.
        let reason = reason.map(|reason| reason.chars().take(register::MAX_COLUMN_CHARS).collect::<String>());
        let now = laravel::now();
        let status = match reason {
            Some(_) => CandidateStatus::Skipped,
            None => CandidateStatus::Queued,
        };
        let retry_after = reason.as_ref().map(|_| now.clone().plus(RETRY_DAYS.days()).timestamp());
        update!(candidate {
            status: status,
            reason: reason,
            decided_at: now.timestamp(),
            retry_after: retry_after,
        })
        .await?;
    }
    Ok(true)
}

/// Registers the candidate, starts its first run and records the packages it was found by.
async fn add(candidate: &Candidate, slug: &str) -> laravel::Result<()> {
    let entry = Entry {
        repo: candidate.repo.clone(),
        title: None,
        registries: Vec::new(),
        docs_url: None,
        license: candidate.license.clone(),
        stars: candidate.stars,
        note: None,
    };
    queue::add(&entry)
        .await
        .map_err(|error| laravel::Error::msg(error.to_string()))?;
    let library = Library::query().filter(Library::slug.eq(slug)).first_or_fail().await?;
    let ranks: Vec<RegistryRank> = serde_json::from_value(candidate.registries.clone())?;
    for rank in ranks {
        packages::record(library.id, &rank.registry, &rank.name).await?;
    }
    Ok(())
}
