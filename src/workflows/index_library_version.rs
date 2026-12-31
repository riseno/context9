use laravel::queue::Queueable;
use laravel::time::ToSpan;
use laravel::workflow::{PendingStart, Run, Started, StepFailed, workflow};

use crate::http::middleware::client_network::without_caller;
use crate::ingest::embedding::Embedded;
use crate::ingest::pipeline::{self, Staged};
use crate::models::LibraryOrigin;

/// The queue of on-demand libraries' runs, worked apart from `indexing` so a lookup's run never
/// waits in front of an operator's.
pub const ONDEMAND_QUEUE: &str = "ondemand";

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

    /// The version's run, started unless one is live (`index.{id}`), on the queue of a library of
    /// `origin`: [`ONDEMAND_QUEUE`] for an on-demand one, `indexing` for an operator's. The run and
    /// its jobs keep the context's values, so the caller's network and key are left out.
    pub async fn start_once(self, origin: LibraryOrigin) -> laravel::Result<Started> {
        without_caller(self.pending_start(origin)).await
    }

    /// [`start_once`](Self::start_once) still to be changed, for a command, which has no caller.
    pub fn pending_start(self, origin: LibraryOrigin) -> PendingStart<Self, Started> {
        let id = self.library_version_id;
        let start = self.start().unique(format!("index.{id}"));
        match origin {
            LibraryOrigin::OnDemand => start.on_queue(ONDEMAND_QUEUE),
            LibraryOrigin::Operator => start,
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
            staged.embedding = embed(run, "embed".to_owned(), id, &staged).await?;
            let mut slice = 1;
            while staged.embedding.more {
                // A big library embeds in slices, each a job of its own: the sleep queues the next
                // slice behind the runs waiting for the worker.
                run.sleep(1.seconds()).await?;
                slice += 1;
                let next = embed(run, format!("embed {slice}"), id, &staged).await?;
                staged.embedding = Embedded {
                    reused: staged.embedding.reused + next.reused,
                    embedded: staged.embedding.embedded + next.embedded,
                    tokens: staged.embedding.tokens + next.tokens,
                    more: next.more,
                };
            }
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

/// One slice of the embedding. A busy embeddings server is waited out for hours rather than
/// failing the run; each try resumes after the last batch it saved.
async fn embed(run: &Run, name: String, id: u64, staged: &Staged) -> laravel::Result<Embedded> {
    run.step(name, pipeline::embed(id, staged))
        .tries(12)
        .backoff([30.seconds(), 2.minutes(), 10.minutes(), 30.minutes()])
        .await
}
