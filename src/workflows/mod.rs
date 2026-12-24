use laravel::queue;

mod index_library_version;

pub use index_library_version::IndexLibraryVersion;

/// Whether no job waits on the indexing queue, the one time an overdue run may have lost its
/// wake-up. A run overdue behind a busy queue still has its job queued, and recovering it then
/// adds a second advance that the framework never folds into the first.
pub async fn indexing_queue_idle() -> laravel::Result<bool> {
    let manager = queue::manager();
    let sizes = manager.sizes(manager.default_connection(), "indexing").await?;
    Ok(sizes.is_none_or(|sizes| sizes.pending == 0))
}
