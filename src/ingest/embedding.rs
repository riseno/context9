//! A snippet's embedding: the text it is computed from, and reuse. A snippet whose embedding space
//! (the model and the size asked for), prefix and text hash like another snippet's (any
//! generation, version or library) copies that vector instead of embedding again; vectors live
//! only in `snippets`, so nothing needs evicting.

use std::time::{Duration, Instant};

use laravel::db;
use laravel::model::update;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::ai::{self, Input};
use crate::config::embeddings::Embeddings;
use crate::models::{IndexRun, Snippet};

// ponytail: a character cap keeps CPU embedding time bounded; nomic-embed-text truncates at 2048 tokens anyway.
pub const MAX_EMBED_CHARS: usize = 6000;

/// One indexing batch in flight per process. A CPU server embeds one batch at a time, so a batch
/// sent beside another run's waited behind it, and the wait counted against its timeout.
static IN_FLIGHT: Semaphore = Semaphore::const_new(1);

/// What one embedding run did, for the run's stats.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Embedded {
    pub reused: u64,
    pub embedded: u64,
    /// The tokens of the embedded snippets, which is what the provider was sent.
    #[serde(default)]
    pub tokens: u64,
    /// Stopped at `EMBEDDINGS_SLICE_SECONDS` with snippets left; left out of the run's stats.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// The text sent to the embedder: title, description and content, newline-joined, cut to
/// `MAX_EMBED_CHARS` characters.
pub fn text(title: &str, description: &str, content: &str) -> String {
    format!("{title}\n{description}\n{content}")
        .chars()
        .take(MAX_EMBED_CHARS)
        .collect()
}

/// SHA-256 hex of the embedding space, the document prefix and `text`: everything the vector
/// depends on. Without `EMBEDDINGS_REQUEST_DIMENSIONS` the space is the model, as the hash had
/// before spaces, so those vectors are still reused.
pub fn hash(config: &Embeddings, text: &str) -> String {
    let input = format!("{}\0{}{text}", config.space(), config.document_prefix);
    hex::encode(Sha256::digest(input.as_bytes()))
}

/// Copies a vector into each of the generation's unembedded snippets from any snippet with the
/// same `embed_hash` and a vector `EMBEDDINGS_DIMENSIONS` long: a run staged before spaces were
/// recorded carries the bare model's hashes after a switch to another size. Returns the count.
pub async fn reuse(version_id: u64, generation: i32) -> laravel::Result<u64> {
    let dimensions = i64::try_from(Embeddings::current().dimensions)?;
    db::query!(
        "UPDATE snippets s SET embedding = o.embedding
         FROM (SELECT DISTINCT ON (embed_hash) embed_hash, embedding FROM snippets
               WHERE embedding IS NOT NULL AND vector_dims(embedding) = {dimensions} AND embed_hash IN (
                   SELECT embed_hash FROM snippets
                   WHERE library_version_id = {version_id} AND generation = {generation} AND embedding IS NULL)) o
         WHERE s.library_version_id = {version_id} AND s.generation = {generation}
           AND s.embedding IS NULL AND s.embed_hash = o.embed_hash"
    )
    .update()
    .await
}

/// Reuses what it can, then embeds the rest of the generation's snippets one
/// `EMBEDDINGS_BATCH_SIZE` batch per call, each saved as it returns, so a retry resumes after the
/// last batch. A batch that fails is sent again in halves, down to one text, as a busy CPU server
/// can take longer than the timeout for a batch of long snippets. Past `EMBEDDINGS_SLICE_SECONDS`
/// it stops after a batch with `more` set. Reuse runs before every batch, so a text repeated
/// within the run is embedded once. Each saved batch touches the version's unfinished run, which
/// tells the on-demand status the run is moving.
pub async fn embed_pending(version_id: u64, generation: i32) -> laravel::Result<Embedded> {
    let config = Embeddings::current();
    let slice = Duration::from_secs(config.slice_seconds);
    let started = Instant::now();
    let mut batch_size = u64::try_from(config.batch_size.max(1)).unwrap_or(u64::MAX);
    let mut counts = Embedded::default();
    loop {
        counts.reused += reuse(version_id, generation).await?;
        let batch = Snippet::query()
            .filter(
                Snippet::library_version_id.eq(version_id)
                    & Snippet::generation.eq(generation)
                    & Snippet::embedding.is_null(),
            )
            .order_by(Snippet::id)
            .limit(batch_size)
            .get()
            .await?;
        if batch.is_empty() {
            return Ok(counts);
        }
        if counts.embedded > 0 && started.elapsed() >= slice {
            counts.more = true;
            return Ok(counts);
        }
        let texts: Vec<String> = batch
            .iter()
            .map(|snippet| text(&snippet.title, &snippet.description, &snippet.content))
            .collect();
        let embedded = {
            let _permit = IN_FLIGHT.acquire().await.expect("IN_FLIGHT is never closed");
            ai::embed(&texts, Input::Document).await
        };
        let vectors = match embedded {
            Ok(vectors) => vectors,
            Err(error) if batch_size > 1 => {
                batch_size /= 2;
                tracing::warn!(%error, batch_size, "an embedding batch failed; sending it in halves");
                continue;
            }
            Err(error) => return Err(error),
        };
        for (mut snippet, vector) in batch.into_iter().zip(vectors) {
            update!(snippet { embedding: vector }).await?;
            counts.embedded += 1;
            counts.tokens += u64::try_from(snippet.token_count).unwrap_or_default();
        }
        let runs =
            IndexRun::query().filter(IndexRun::library_version_id.eq(version_id) & IndexRun::finished_at.is_null());
        update!(runs { stage: "embed" }).await?;
    }
}
