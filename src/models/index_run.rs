use laravel::model::{BelongsTo, model};
use laravel::time::Timestamp;

use crate::models::LibraryVersion;

#[model]
pub struct IndexRun {
    pub id: u64,
    pub library_version_id: u64,
    pub workflow_run_id: Option<String>,
    pub stage: String,
    pub stats: Option<serde_json::Value>,
    pub error: Option<String>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    /// When the run last moved; set on every write, as each batch its embedding saves.
    pub updated_at: Option<Timestamp>,

    #[belongs_to]
    pub library_version: BelongsTo<LibraryVersion>,
}
