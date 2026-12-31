mod catalogue;
mod eval;
mod feedback;
mod library;
mod ops;
mod prune;
mod seed;

use laravel::schedule::{self, Schedule};
use laravel::time::ToSpan;

use crate::config::catalogue::Catalogue;
use crate::feeds::{self, heads};
use crate::ingest::refresh;
use crate::ondemand::requeue;
use crate::retrieval::trust;
use crate::seed::discover;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.use_cache("database");
    schedule
        .call(refresh_due)
        .name("refresh-due")
        .every_fifteen_minutes()
        .without_overlapping_for(30.minutes())
        .on_one_runner();
    schedule
        .call(refresh_trust)
        .name("trust-refresh")
        .daily()
        .without_overlapping_for(1.hours())
        .on_one_runner();
    schedule
        .call(requeue_stalled)
        .name("ondemand-requeue")
        .every_five_minutes()
        .without_overlapping_for(10.minutes())
        .on_one_runner();
    schedule
        .command("alerts:check")
        .every_five_minutes()
        .without_overlapping_for(10.minutes())
        .on_one_runner();
    // The indexing cluster's scheduler runs it, as one runner.
    schedule
        .command("backup:run")
        .daily_at("03:15")
        .without_overlapping_for(40.minutes())
        .on_one_runner();
    schedule
        .command("workflow:recover")
        .every_five_minutes()
        .on_one_runner()
        .when(crate::workflows::indexing_queue_idle);
    // Each guard outlasts its task's longest run, so that no two run at once.
    schedule
        .call(discover_catalogue)
        .name("catalogue-discover")
        .hourly()
        .without_overlapping_for(6.hours())
        .on_one_runner();
    schedule
        .call(drain_catalogue)
        .name("catalogue-drain")
        .every_ten_minutes()
        .without_overlapping_for(30.minutes())
        .on_one_runner();
    schedule
        .call(pull_feeds)
        .name("feeds-pull")
        .every_fifteen_minutes()
        .without_overlapping_for(2.hours())
        .on_one_runner();
    schedule
        .call(scan_heads)
        .name("heads-scan")
        .hourly()
        .without_overlapping_for(6.hours())
        .on_one_runner();
}

async fn refresh_due() -> laravel::Result<()> {
    let summary = refresh::run_due().await?;
    tracing::info!(
        summary.checked,
        summary.started,
        summary.failed,
        "refreshed due versions"
    );
    Ok(())
}

async fn refresh_trust() -> laravel::Result<()> {
    let scored = trust::recompute_all().await?;
    tracing::info!(scored, "recomputed trust scores");
    Ok(())
}

async fn requeue_stalled() -> laravel::Result<()> {
    let started = requeue::requeue_stalled().await?;
    tracing::info!(started, "requeued stalled on-demand runs");
    Ok(())
}

/// Does nothing while `CATALOGUE_DISCOVER` is off, as [`drain_catalogue`] does, or until a
/// discovery is due.
pub async fn discover_catalogue() -> laravel::Result<()> {
    let Some(report) = discover::discover_due().await? else {
        return Ok(());
    };
    tracing::info!(
        added = report.added.len(),
        skipped = report.skipped.len(),
        stopped = report.stopped,
        "discovered libraries"
    );
    Ok(())
}

pub async fn drain_catalogue() -> laravel::Result<()> {
    let run = discover::drain(false).await?;
    tracing::info!(
        queued = run.queued.len(),
        run.waiting,
        stopped = run.stopped,
        "drained candidates"
    );
    Ok(())
}

/// Does nothing while `CATALOGUE_FEEDS` is off.
pub async fn pull_feeds() -> laravel::Result<()> {
    for (feed, outcome) in feeds::run_all(false).await? {
        match outcome {
            Ok(run) => tracing::info!(
                feed,
                run.events,
                run.matched,
                run.checked,
                run.started,
                "pulled a release feed"
            ),
            Err(error) => laravel::report(error),
        }
    }
    Ok(())
}

/// Does nothing while `CATALOGUE_FEEDS` is off.
pub async fn scan_heads() -> laravel::Result<()> {
    if !Catalogue::current().feeds {
        return Ok(());
    }
    // No limit: one run takes every library that is due, and most hours few are.
    let run = heads::scan(usize::MAX, false).await?;
    tracing::info!(run.libraries, run.calls, run.moved, run.started, "scanned GitHub heads");
    Ok(())
}
