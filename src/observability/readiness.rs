//! Whether the server can answer (`GET /ready`, `docs/ops/RUNBOOK.md`, "Health"): a dead
//! database apart from a slow embedder. Each outcome is kept in the process a while, so however
//! often `/ready` is asked, the database sees at most three queries a second and the embedder one
//! call every 15 seconds. The state is the application's, so each test has its own.

use std::collections::HashSet;
use std::sync::Arc;

use laravel::container::singleton;
use laravel::db;
use laravel::task;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use serde::Serialize;
use tokio::sync::Mutex;

use crate::ai::{self, Input};
use crate::config::ondemand::OnDemand;
use crate::retrieval::shed::{self, Mode};

/// Every migration compiled in, as `build.rs` lists them.
const MIGRATIONS: &str = env!("CONTEXT9_MIGRATIONS");
const DATABASE_KEPT: SignedDuration = SignedDuration::from_secs(1);
/// A hosted provider bills every embedding.
const EMBEDDER_KEPT: SignedDuration = SignedDuration::from_secs(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Ok,
    /// Works, less well: queries answer from full text alone, or on-demand lookups get GitHub's
    /// anonymous 60 calls an hour.
    Degraded,
    Failing,
    /// Not checked: the database is down.
    Unknown,
    /// Not needed as the server is set up.
    Off,
}

/// Each check by name. Only a failing one makes the server unready.
pub async fn check() -> laravel::Result<[(&'static str, Check); 5]> {
    let kept = laravel::resolve::<Kept>().await?;
    let (databases, embedder) = tokio::join!(
        kept.database.get_or(DATABASE_KEPT, database()),
        kept.embedder.get_or(EMBEDDER_KEPT, embedder()),
    );
    let ([database, migrations, queue], embedder) = (databases?, embedder?);
    Ok([
        ("database", database),
        ("migrations", migrations),
        ("queue", queue),
        ("embedder", embedder),
        ("github_token", github_token()),
    ])
}

/// [`check`] without the embedder's, which needs a probe: `alerts:check` runs in the scheduler's
/// process, which has neither the server's queries nor its kept probe, and the queries tell it
/// how the embedder does instead (`shed::lexical_since`).
pub async fn check_without_embedder() -> laravel::Result<[(&'static str, Check); 4]> {
    let kept = laravel::resolve::<Kept>().await?;
    let [database, migrations, queue] = kept.database.get_or(DATABASE_KEPT, database()).await?;
    Ok([
        ("database", database),
        ("migrations", migrations),
        ("queue", queue),
        ("github_token", github_token()),
    ])
}

/// The database, its migrations and the queue's table: one query each, within a second each.
async fn database() -> [Check; 3] {
    if answered(db::query!("SELECT 1").statement()).await.is_none() {
        return [Check::Failing, Check::Unknown, Check::Unknown];
    }
    let migrations = match answered(db::query!("SELECT migration FROM migrations").select()).await {
        Some(rows) => {
            let ran: HashSet<String> = rows.iter().filter_map(|row| row.try_get("migration").ok()).collect();
            passes(MIGRATIONS.split(',').all(|name| ran.contains(name)))
        }
        None => Check::Failing,
    };
    let queue = passes(
        answered(db::query!("SELECT 1 FROM jobs LIMIT 1").statement())
            .await
            .is_some(),
    );
    [Check::Ok, migrations, queue]
}

/// `query`'s answer, unless it failed or took over a second.
async fn answered<T>(query: impl IntoFuture<Output = laravel::Result<T>>) -> Option<T> {
    match task::timeout(1.seconds(), query).await.and_then(|answer| answer) {
        Ok(answer) => Some(answer),
        Err(error) => {
            tracing::warn!(%error, "a readiness query failed");
            None
        }
    }
}

/// One query embedding of a word within two seconds. None is made while queries are shed, nor
/// without a free permit, so `/ready` never takes the embedder from a caller.
async fn embedder() -> Check {
    if !matches!(shed::mode().await, Ok(Mode::Normal)) {
        return Check::Degraded;
    }
    let Ok(Some(_permit)) = shed::embed_permit().await else {
        return Check::Degraded;
    };
    let word = ["ready".to_owned()];
    match task::timeout(2.seconds(), ai::embed(&word, Input::Query))
        .await
        .and_then(|embedded| embedded)
    {
        Ok(_) => Check::Ok,
        Err(error) => {
            ai::warn_failed(&error, "/ready reports the embedder degraded");
            Check::Degraded
        }
    }
}

/// Without a token, on-demand lookups still work, within GitHub's anonymous limit, and every
/// read is untouched; a production start refuses it anyway.
fn github_token() -> Check {
    let on_demand = OnDemand::current();
    match (on_demand.enabled, on_demand.github_token.is_empty()) {
        (false, _) => Check::Off,
        (true, false) => Check::Ok,
        (true, true) => Check::Degraded,
    }
}

fn passes(passed: bool) -> Check {
    match passed {
        true => Check::Ok,
        false => Check::Failing,
    }
}

#[singleton]
#[derive(Default)]
struct Kept {
    database: Memo<[Check; 3]>,
    embedder: Memo<Check>,
}

/// A check's last outcome and when it was made, on the app's clock. A check runs in a task of its
/// own that holds the lock until it has kept its outcome: a request arriving meanwhile waits for
/// that outcome, and one that goes away leaves the check running, so a caller that hangs up
/// cannot start a check per call.
struct Memo<T>(Arc<Mutex<Option<(Timestamp, T)>>>);

impl<T> Default for Memo<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(None)))
    }
}

impl<T: Copy + Send + 'static> Memo<T> {
    async fn get_or(
        &self,
        kept: SignedDuration,
        check: impl Future<Output = T> + Send + 'static,
    ) -> laravel::Result<T> {
        let mut last = Arc::clone(&self.0).lock_owned().await;
        if let Some((at, outcome)) = *last
            && laravel::now().timestamp().duration_since(at) < kept
        {
            return Ok(outcome);
        }
        let checked = task::spawn(async move {
            let outcome = check.await;
            *last = Some((laravel::now().timestamp(), outcome));
            outcome
        });
        Ok(checked.await?)
    }
}
