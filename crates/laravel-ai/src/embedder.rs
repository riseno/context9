use laravel::http::client::{self, Backoff};
use laravel::time::ToSpan;
use serde::Deserialize;
use serde_json::json;

use crate::Embeddings;

/// What a text is, for models that embed documents and queries differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Document,
    Query,
}

#[derive(Debug, Clone)]
pub struct Embedder {
    config: Embeddings,
}

#[derive(Deserialize)]
struct Response {
    data: Vec<Datum>,
}

#[derive(Deserialize)]
struct Datum {
    index: usize,
    embedding: Vec<f32>,
}

impl Embedder {
    pub fn new(config: Embeddings) -> Self {
        Self { config }
    }

    pub fn dimensions(&self) -> usize {
        self.config.dimensions
    }

    /// One vector per text, in the same order, requested `batch_size` texts at a time.
    pub async fn embed(&self, texts: &[String], input: Input) -> laravel::Result<Vec<Vec<f32>>> {
        let prefix = match input {
            Input::Document => &self.config.document_prefix,
            Input::Query => &self.config.query_prefix,
        };
        let url = format!("{}/embeddings", self.config.url.trim_end_matches('/'));
        let timeout = i64::try_from(self.config.timeout_seconds).unwrap_or(i64::MAX);

        let mut vectors = Vec::with_capacity(texts.len());
        for batch in texts.chunks(self.config.batch_size.max(1)) {
            let inputs: Vec<String> = batch.iter().map(|text| format!("{prefix}{text}")).collect();
            let mut request = client::post(&url)
                .json(json!({ "model": self.config.model, "input": inputs }))
                .timeout(timeout.seconds())
                .retry(3, Backoff::exponential(200.milliseconds()));
            if !self.config.api_key.is_empty() {
                request = request.token(&self.config.api_key);
            }
            let mut data = request.await?.json::<Response>()?.data;
            data.sort_by_key(|datum| datum.index);

            if data.len() != batch.len() {
                return Err(laravel::Error::msg(format!(
                    "the embeddings server returned {} vectors for {} inputs",
                    data.len(),
                    batch.len()
                )));
            }
            for datum in data {
                if datum.embedding.len() != self.config.dimensions {
                    return Err(laravel::Error::msg(format!(
                        "expected {}-dimensional embeddings from {}, got {}",
                        self.config.dimensions,
                        self.config.model,
                        datum.embedding.len()
                    )));
                }
                vectors.push(datum.embedding);
            }
        }
        Ok(vectors)
    }
}
