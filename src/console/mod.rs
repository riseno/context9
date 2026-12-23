mod inspire;
mod library;

use laravel::schedule::{self, Schedule};
use laravel::time::ToSpan;

use crate::ingest::refresh;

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
