//! The daily head scan: one GraphQL call per [`BATCH`] GitHub libraries reads each default
//! branch's head and documentation tree, and a run starts only where the documentation moved.
//! Without a documentation directory every commit moves it, so such a library also waits for its
//! tier's interval.

use laravel::db;
use laravel::model::update;
use laravel::task;
use laravel::time::{Dates, ToSpan};
use serde::Serialize;
use serde_json::Value;

use crate::config::ondemand::OnDemand;
use crate::config::refresh::Refresh;
use crate::ingest::host::{self, Host, RateLimited};
use crate::ingest::{git, refresh};
use crate::models::{Library, LibraryKind, LibraryVersion};

const BATCH: usize = 50;
/// Short of a day, so that a daily scan takes every library however long the last one ran.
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
/// otherwise is reported and its libraries go to the back of the queue, so that they block no
/// other. A dry run asks GitHub, and writes and starts nothing.
pub async fn scan(limit: usize, dry_run: bool) -> laravel::Result<ScanRun> {
    let mut run = ScanRun::default();
    if OnDemand::current().github_token.is_empty() {
        tracing::warn!("the GitHub head scan did nothing: GITHUB_TOKEN is not set");
        return Ok(run);
    }
    for due in due(limit).await?.chunks(BATCH) {
        let mut batch = Vec::with_capacity(due.len());
        for &(id, queries) in due {
            let version = LibraryVersion::find_or_fail(id).await?;
            let library = Library::find_or_fail(version.library_id).await?;
            batch.push((version, library, queries));
        }
        run.libraries += batch.len() as u64;
        let selections: Vec<String> = batch
            .iter()
            .enumerate()
            .filter_map(|(index, (version, library, _))| selection(&format!("r{index}"), version, library))
            .collect();
        let mut answer = None;
        if !selections.is_empty() {
            if run.calls > 0 {
                task::sleep(host::SURVEY_PAUSE).await;
            }
            run.calls += 1;
            match ask(&selections, dry_run).await {
                Ok(answered) => answer = Some(answered),
                Err(error) => {
                    let limited = error.is::<RateLimited>();
                    laravel::report(error);
                    if limited {
                        break;
                    }
                }
            }
        }
        match answer {
            Some(answer) => {
                if let Err(error) = apply(&mut batch, &answer, dry_run, &mut run).await {
                    laravel::report(error);
                }
            }
            None if !dry_run => {
                for (version, ..) in &batch {
                    mark(version.id, None).await?;
                }
            }
            None => {}
        }
    }
    Ok(run)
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
            mark(version.id, learned).await?;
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
async fn mark(version_id: u64, docs_oid: Option<String>) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    db::query!(
        "UPDATE library_versions SET scanned_at = {now}, docs_oid = COALESCE({docs_oid}, docs_oid)
         WHERE id = {version_id}"
    )
    .update()
    .await?;
    Ok(())
}
