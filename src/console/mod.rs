mod eval;
mod feedback;
mod inspire;
mod library;
mod ops;
mod prune;
mod seed;

use laravel::schedule::{self, Schedule};
use laravel::time::ToSpan;

use crate::ingest::refresh;
use crate::ondemand::requeue;
use crate::retrieval::trust;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.use_cache("database");
    schedule.command("inspire").hourly();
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
