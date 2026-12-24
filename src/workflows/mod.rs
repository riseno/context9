use laravel::queue;

mod index_library_version;

pub use index_library_version::{IndexLibraryVersion, ONDEMAND_QUEUE};

/// Whether no job waits on the queues index runs use (`indexing` and [`ONDEMAND_QUEUE`]), the one
/// time an overdue run may have lost its wake-up. A run overdue behind a busy queue still has its
/// job queued, and recovering it then adds a second advance that the framework never folds into
/// the first.
pub async fn indexing_queue_idle() -> laravel::Result<bool> {
    let manager = queue::manager();
    for name in ["indexing", ONDEMAND_QUEUE] {
        let sizes = manager.sizes(manager.default_connection(), name).await?;
        if sizes.is_some_and(|sizes| sizes.pending > 0) {
            return Ok(false);
        }
    }
    Ok(true)
}
