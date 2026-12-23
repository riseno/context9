//! A first run that stopped moving, its workflow gone, is started again so the library does not
//! stay "being indexed" forever. A run whose queue job was lost still holds its unique key; the
//! scheduled `workflow:recover` wakes that one.

use laravel::db;
use laravel::model::update;
use laravel::time::{Dates, Timestamp, ToSpan};
use laravel::workflow::Started;

use crate::config::ondemand::OnDemand;
use crate::models::{LibraryVersion, VersionState};
use crate::workflows::IndexLibraryVersion;

/// Starts the run of every on-demand default version still queued or indexing
/// `ONDEMAND_STALE_MINUTES` after it last changed; a live run keeps the start a no-op. Returns how
/// many runs were started.
pub async fn requeue_stalled() -> laravel::Result<u64> {
    let stale = i64::try_from(OnDemand::current().stale_minutes).unwrap_or(i64::MAX);
    let stale_before: Timestamp = laravel::now().minus(stale.minutes()).timestamp();
    let rows = db::query!(
        "SELECT v.id FROM library_versions v JOIN libraries l ON l.id = v.library_id
         WHERE l.origin = 'on_demand' AND v.is_default AND v.generation = 0
           AND v.state IN ('queued', 'indexing') AND v.updated_at < {stale_before}
         ORDER BY v.id"
    )
    .select()
    .await?;

    let mut started = 0;
    for row in &rows {
        let id: u64 = row.try_get("id")?;
        let run = IndexLibraryVersion::new(id)
            .start()
            .unique(format!("index.{id}"))
            .await?;
        if let Started::New(_) = run {
            // Restarts the stall clock, unless the new run already moved the version on.
            update!(LibraryVersion::query().filter(
                LibraryVersion::id.eq(id)
                    & LibraryVersion::generation.eq(0)
                    & LibraryVersion::state.is_in([VersionState::Queued, VersionState::Indexing])
            ) {
                state: VersionState::Queued,
            })
            .await?;
            started += 1;
        }
    }
    Ok(started)
}
