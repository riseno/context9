//! AI provider clients for Laravel Rust. v0: embeddings from any OpenAI-compatible
//! `/v1/embeddings` server (Ollama, llama.cpp, TEI, hosted APIs).

mod embedder;

use laravel::config::{Config, Env, Section};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

pub use embedder::{Embedder, Input};

#[derive(Debug, Clone, Section)]
pub struct Embeddings {
    /// Base URL of the OpenAI-compatible API; requests go to `{url}/embeddings`.
    #[env("EMBEDDINGS_URL", default = "http://127.0.0.1:11434/v1")]
    pub url: String,
    #[env("EMBEDDINGS_MODEL", default = "nomic-embed-text")]
    pub model: String,
    /// Sent as a bearer token when set.
    #[env("EMBEDDINGS_API_KEY", default = "")]
    pub api_key: String,
    #[env("EMBEDDINGS_DIMENSIONS", default = 768)]
    pub dimensions: usize,
    #[env("EMBEDDINGS_BATCH_SIZE", default = 32)]
    pub batch_size: usize,
    /// Per request. CPU servers take seconds per batch.
    #[env("EMBEDDINGS_TIMEOUT_SECONDS", default = 120)]
    pub timeout_seconds: u64,
    /// nomic-embed-text expects task prefixes; set both empty for models that do not.
    #[env("EMBEDDINGS_DOCUMENT_PREFIX", default = "search_document: ")]
    pub document_prefix: String,
    #[env("EMBEDDINGS_QUERY_PREFIX", default = "search_query: ")]
    pub query_prefix: String,
}

/// Registers the [`Embeddings`] config section and an [`Embedder`] singleton.
pub struct AiServiceProvider;

impl ServiceProvider for AiServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.singleton(async |app| Ok(Embedder::new(app.config().section::<Embeddings>().clone())));
    }
}
