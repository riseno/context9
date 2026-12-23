use laravel::container::Inject;
use laravel::queue::Queueable;
use laravel::workflow::{Run, StepFailed, workflow};
use laravel_ai::Embedder;

use crate::ingest::pipeline;

/// Indexes one library version: fetch and parse, embed, then swap the served generation. Steps
/// record only counts, since a later step may run on another worker without the checkout.
#[derive(Queueable)]
pub struct IndexLibraryVersion {
    pub library_version_id: u64,
}

#[workflow(name = "context9.index_library_version", queue = "indexing")]
impl IndexLibraryVersion {
    async fn handle(self, run: &Run, embedder: Inject<Embedder>) -> laravel::Result<()> {
        let id = self.library_version_id;
        let run_id = run.id().to_string();

        let staged = run
            .step("fetch and parse", pipeline::fetch_and_stage(id, &run_id))
            .await?;
        run.step("embed", pipeline::embed_pending(id, staged.generation, &embedder))
            .await?;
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
