//! The daily head scan: one GraphQL call per [`BATCH`] GitHub libraries reads each default
//! branch's head and documentation tree, and a run starts only where the documentation moved.

use laravel::db;
use laravel::model::update;
use serde::Serialize;
use serde_json::Value;

use crate::config::ondemand::OnDemand;
use crate::ingest::host::{self, Host};
use crate::ingest::{git, refresh};
use crate::models::{Library, LibraryVersion};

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
/// pinned to a ref is left to `refresh::run_due`. A call that fails is reported, and its libraries
/// stay at the head of the queue. A dry run asks GitHub, and writes and starts nothing.
pub async fn scan(limit: usize, dry_run: bool) -> laravel::Result<ScanRun> {
    let mut run = ScanRun::default();
    if OnDemand::current().github_token.is_empty() {
        tracing::warn!("the GitHub head scan did nothing: GITHUB_TOKEN is not set");
        return Ok(run);
    }
    for ids in due(limit).await?.chunks(BATCH) {
        let mut batch = Vec::with_capacity(ids.len());
        for &id in ids {
            let version = LibraryVersion::find_or_fail(id).await?;
            let library = Library::find_or_fail(version.library_id).await?;
            batch.push((version, library));
        }
        run.libraries += batch.len() as u64;
        run.calls += 1;
        if let Err(error) = scan_batch(&mut batch, dry_run, &mut run).await {
            laravel::report(error);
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

async fn due(limit: usize) -> laravel::Result<Vec<u64>> {
    let now = laravel::now().timestamp();
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = db::query!(
        "SELECT v.id FROM library_versions v JOIN libraries l ON l.id = v.library_id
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
    rows.iter().map(|row| row.try_get("id")).collect()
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

async fn scan_batch(batch: &mut [(LibraryVersion, Library)], dry_run: bool, run: &mut ScanRun) -> laravel::Result<()> {
    let selections: Vec<String> = batch
        .iter()
        .enumerate()
        .filter_map(|(index, (version, library))| selection(&format!("r{index}"), version, library))
        .collect();
    let answer = host::github_graphql(&format!("query {{ {} }}", selections.join(" "))).await?;
    let errors = answer["errors"].as_array().map(Vec::as_slice).unwrap_or_default();
    if !answer["data"].is_object() {
        let message = errors.first().and_then(|error| error["message"].as_str());
        return Err(laravel::Error::msg(format!(
            "GitHub's GraphQL API answered no data: {}",
            message.unwrap_or("no reason given")
        )));
    }

    for (index, (version, library)) in batch.iter_mut().enumerate() {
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
                if !dry_run {
                    refresh::start(version.id, library, false).await?;
                    run.started += 1;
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
