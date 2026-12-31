//! The head scan: one GraphQL call per [`BATCH`] GitHub libraries reads each default
//! branch's head and documentation tree, and a run starts only where the documentation moved.
//! Without a documentation directory every commit moves it, so such a library also waits for its
//! tier's interval.

use std::sync::atomic::{AtomicU64, Ordering};

use laravel::db;
use laravel::model::update;
use laravel::time::{Dates, ToSpan};
use serde::Serialize;
use serde_json::Value;

use crate::config::ondemand::OnDemand;
use crate::config::refresh::Refresh;
use crate::ingest::host::{self, Host, RateLimited};
use crate::ingest::{git, refresh};
use crate::models::{Library, LibraryKind, LibraryVersion};
use crate::seed::discover::Batches;

const BATCH: usize = 50;
/// Short of a day, so that each library is read daily whatever hour the last scan reached it.
const FRESH_HOURS: i32 = 20;
const TREE: &str = "... on Commit { tree { oid entries { name type oid } } }";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ScanRun {
    pub libraries: u64,
    pub calls: u64,
    pub moved: u64,
    pub started: u64,
}

/// Scans up to `limit` GitHub libraries' default versions not scanned in [`FRESH_HOURS`] (doubled
/// for each failure in a row, as `refresh::interval` does), the longest unscanned first. A version
/// pinned to a ref is left to `refresh::run_due`. A rate limit ends the scan; a call that fails
/// otherwise is halved until only the repository at fault goes unread, and what went unread is not
/// marked scanned. A repository GitHub answers about without its head waits its turn like the others,
/// but is not marked read. A dry run asks GitHub, and writes and starts nothing.
pub async fn scan(limit: usize, dry_run: bool) -> laravel::Result<ScanRun> {
    let mut run = ScanRun::default();
    if OnDemand::current().github_token.is_empty() {
        tracing::warn!("the GitHub head scan did nothing: GITHUB_TOKEN is not set");
        return Ok(run);
    }
    let due = due(limit).await?;
    let calls = AtomicU64::new(0);
    let mut batches = Batches::new(&due, BATCH);
    loop {
        match batches.next(|due| read(due, dry_run, &calls)).await {
            Ok(Some((due, answered))) => {
                run.libraries += due.len() as u64;
                if let Some((mut batch, answer)) = answered
                    && let Err(error) = apply(&mut batch, &answer, dry_run, &mut run).await
                {
                    laravel::report(error);
                }
            }
            Ok(None) => break,
            Err(error) => {
                laravel::report(error);
                break;
            }
        }
    }
    run.calls = calls.into_inner();
    Ok(run)
}

type Loaded = Vec<(LibraryVersion, Library, i64)>;

/// The versions still there, and GitHub's answer about them.
async fn read(due: &[(u64, i64)], dry_run: bool, calls: &AtomicU64) -> laravel::Result<(Loaded, Value)> {
    let mut batch = Vec::with_capacity(due.len());
    for &(id, queries) in due {
        let Some(version) = LibraryVersion::find(id).await? else {
            continue;
        };
        let Some(library) = Library::find(version.library_id).await? else {
            continue;
        };
        batch.push((version, library, queries));
    }
    let selections: Vec<String> = batch
        .iter()
        .enumerate()
        .filter_map(|(index, (version, library, _))| selection(&format!("r{index}"), version, library))
        .collect();
    let answer = match selections.is_empty() {
        true => Value::Null,
        false => {
            calls.fetch_add(1, Ordering::Relaxed);
            ask(&selections, dry_run).await?
        }
    };
    Ok((batch, answer))
}

/// Whether [`scan`], given a token, watches this default version of an active git library: what
/// `due` selects and `selection` can ask GitHub about.
pub fn covers(repo_url: &str, git_ref: Option<&str>, commit_sha: Option<&str>) -> bool {
    git_ref.is_none()
        && commit_sha.is_some_and(|sha| !sha.is_empty())
        && repo_url.to_ascii_lowercase().starts_with("https://")
        && Host::from_url(repo_url) == Host::GitHub
        && host::owner_and_name(repo_url).is_some()
}

/// Each version's id, and its library's queries of the last 30 days.
async fn due(limit: usize) -> laravel::Result<Vec<(u64, i64)>> {
    let since = laravel::now().minus(30.days()).date();
    let now = laravel::now().timestamp();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = db::query!(
        "SELECT v.id,
                (SELECT COALESCE(SUM(q.queries), 0)::bigint FROM query_stats q
                 WHERE q.library_id = l.id AND q.day > {since}) AS queries
         FROM library_versions v JOIN libraries l ON l.id = v.library_id
         WHERE v.is_default AND v.git_ref IS NULL AND v.commit_sha <> ''
           AND v.state IN ('finalized', 'error') AND l.state = 'active' AND l.kind = 'git'
           AND l.repo_url ~* '^https://(www[.])?github[.]com/'
           AND (v.scanned_at IS NULL
                OR v.scanned_at + make_interval(hours => {FRESH_HOURS} << LEAST(v.check_failures, 5)) <= {now})
           AND NOT EXISTS (SELECT 1 FROM takedowns t
                           WHERE t.slug = lower(l.slug) OR t.repo_url = lower(l.repo_url))
         ORDER BY v.scanned_at NULLS FIRST, v.id
         LIMIT {limit}"
    )
    .select()
    .await?;
    rows.iter()
        .map(|row| Ok((row.try_get("id")?, row.try_get("queries")?)))
        .collect()
}

/// One repository's part of the query. A version that records no documentation id also reads the
/// indexed commit's, to compare the head with.
fn selection(alias: &str, version: &LibraryVersion, library: &Library) -> Option<String> {
    let (owner, name) = host::owner_and_name(&library.repo_url)?;
    let literal = |text: String| Value::from(text).to_string();
    let indexed = version.commit_sha.clone().unwrap_or_default();
    let folder = version.docs_folder.as_deref();
    let (head_tree, docs) = match folder {
        Some(folder) => (
            "",
            format!(
                "docs: object(expression: {}) {{ oid }}",
                literal(format!("HEAD:{folder}"))
            ),
        ),
        None => (TREE, String::new()),
    };
    let baseline = match (&version.docs_oid, folder) {
        (Some(_), _) => String::new(),
        (None, Some(folder)) => format!(
            "baseline: object(expression: {}) {{ oid }}",
            literal(format!("{indexed}:{folder}"))
        ),
        (None, None) => format!("baseline: object(oid: {}) {{ {TREE} }}", literal(indexed)),
    };
    Some(format!(
        "{alias}: repository(owner: {}, name: {}) {{ defaultBranchRef {{ target {{ oid {head_tree} }} }} {docs} {baseline} }}",
        literal(owner),
        literal(name),
    ))
}

/// The [`git::docs_digest`] of an answered commit's root tree.
fn root_digest(commit: &Value) -> Option<String> {
    let tree = &commit["tree"];
    let entries = tree["entries"]
        .as_array()?
        .iter()
        .map(|entry| Some((entry["name"].as_str()?, entry["type"].as_str()?, entry["oid"].as_str()?)))
        .collect::<Option<Vec<_>>>()?;
    Some(git::docs_digest(tree["oid"].as_str()?, entries))
}

pub(crate) async fn ask(selections: &[String], dry_run: bool) -> laravel::Result<Value> {
    let query = format!("query {{ {} }}", selections.join(" "));
    let answer = host::github_graphql(&query, dry_run).await?;
    let errors = answer["errors"].as_array().map(Vec::as_slice).unwrap_or_default();
    let message = errors.first().and_then(|error| error["message"].as_str());
    let message = message.unwrap_or("no reason given");
    if errors.iter().any(|error| error["type"] == "RATE_LIMITED") {
        return Err(RateLimited(message.to_owned()).into());
    }
    if !answer["data"].is_object() {
        return Err(laravel::Error::msg(format!(
            "GitHub's GraphQL API answered no data: {message}"
        )));
    }
    Ok(answer)
}

async fn apply(
    batch: &mut [(LibraryVersion, Library, i64)],
    answer: &Value,
    dry_run: bool,
    run: &mut ScanRun,
) -> laravel::Result<()> {
    let errors = answer["errors"].as_array().map(Vec::as_slice).unwrap_or_default();
    for (index, (version, library, queries)) in batch.iter_mut().enumerate() {
        let alias = format!("r{index}");
        // Anything GitHub could not read in full (not found among them) says nothing of the docs.
        let repository = match errors.iter().any(|error| error["path"][0] == alias.as_str()) {
            true => &Value::Null,
            false => &answer["data"][&alias],
        };
        let target = &repository["defaultBranchRef"]["target"];
        let mut learned = None;
        if let Some(head) = target["oid"].as_str() {
            let (docs, baseline) = match version.docs_folder {
                Some(_) => (
                    repository["docs"]["oid"].as_str().map(str::to_owned),
                    repository["baseline"]["oid"].as_str().map(str::to_owned),
                ),
                None => (root_digest(target), root_digest(&repository["baseline"])),
            };
            let mut served = version.clone();
            served.docs_oid = served.docs_oid.or(baseline);
            if refresh::docs_moved(&served, head, docs.as_deref()) {
                run.moved += 1;
                let undocumented = version.docs_folder.is_none() && docs.as_deref() == target["tree"]["oid"].as_str();
                if !dry_run && (!undocumented || tier_due(version, *queries)) {
                    run.started += u64::from(refresh::start(version.id, library, false).await?);
                    update!(version {
                        checked_at: laravel::now()
                    })
                    .await?;
                }
            } else if version.docs_oid.is_none() {
                learned = docs;
            }
        }
        if !dry_run {
            mark(version.id, target["oid"].is_string(), learned).await?;
        }
    }
    Ok(())
}

/// Whether `refresh::run_due` would check the default version by now, had it no safety net.
fn tier_due(version: &LibraryVersion, queries: i64) -> bool {
    let config = Refresh::current();
    let interval = refresh::interval(
        refresh::tier(queries, &config),
        true,
        LibraryKind::Git,
        version.check_failures,
        &config,
    );
    refresh::is_due(version.checked_at, laravel::now().timestamp(), interval)
}

/// `commit_sha` is left at the indexed commit, so that `refresh::run_due`'s check still sees
/// documentation the digest does not cover.
async fn mark(version_id: u64, read: bool, docs_oid: Option<String>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let read_at = read.then_some(now);
    db::query!(
        "UPDATE library_versions
         SET scanned_at = {now}, read_at = {read_at}, docs_oid = COALESCE({docs_oid}, docs_oid)
         WHERE id = {version_id}"
    )
    .update()
    .await?;
    Ok(())
}
