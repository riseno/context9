use laravel::queue::Queueable;
use laravel::time::ToSpan;
use laravel::workflow::{Run, StepFailed, workflow};

use crate::ingest::{embedding, enrich, pipeline};

/// Indexes one library version: fetch and parse, embed, then swap the served generation. Steps
/// record only counts, since a later step may run on another worker without the checkout.
#[derive(Queueable)]
pub struct IndexLibraryVersion {
    pub library_version_id: u64,
    /// Index even when the ref still names the commit that is served.
    #[serde(default)]
    pub force: bool,
}

impl IndexLibraryVersion {
    pub fn new(library_version_id: u64) -> Self {
        Self {
            library_version_id,
            force: false,
        }
    }

    pub fn forced(library_version_id: u64) -> Self {
        Self {
            library_version_id,
            force: true,
        }
    }
}

#[workflow(name = "context9.index_library_version", queue = "indexing")]
impl IndexLibraryVersion {
    async fn handle(self, run: &Run) -> laravel::Result<()> {
        let id = self.library_version_id;
        let run_id = run.id().to_string();

        let mut staged = run
            .step("fetch and parse", pipeline::fetch_and_stage(id, &run_id, self.force))
            .await?;
        if !staged.unchanged {
            staged.enrichment = run
                .step("enrich", enrich::enrich_pending(id, staged.generation))
                .await?;
            // A busy embeddings server is waited out for hours rather than failing the run; each
            // try resumes after the last batch it saved.
            staged.embedding = run
                .step("embed", embedding::embed_pending(id, staged.generation))
                .tries(12)
                .backoff([30.seconds(), 2.minutes(), 10.minutes(), 30.minutes()])
                .await?;
        }
        run.step("finalize", pipeline::finalize(id, &staged)).await?;
        Ok(())
    }

    async fn failed(self, error: &laravel::Error) -> laravel::Result<()> {
        let message = error
            .downcast_ref::<StepFailed>()
            .map_or_else(|| error.to_string(), |failed| failed.error().to_owned());
        pipeline::fail(self.library_version_id, &message).await
    }
}
