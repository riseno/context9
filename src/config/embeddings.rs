use laravel::config::Section;

/// The OpenAI-compatible embeddings server, registered as the AI provider `embeddings`.
#[derive(Clone, Section)]
pub struct Embeddings {
    /// Base URL of the OpenAI-compatible API; requests go to `{url}/embeddings`.
    #[env("EMBEDDINGS_URL", default = "http://127.0.0.1:11434/v1")]
    pub url: String,
    /// A second server for query embeddings, so a query never waits behind an index run's
    /// batches; empty sends queries to `url` too.
    #[env("EMBEDDINGS_QUERY_URL", default = "")]
    pub query_url: String,
    #[env("EMBEDDINGS_MODEL", default = "nomic-embed-text")]
    pub model: String,
    /// Sent as a bearer token when set.
    #[env("EMBEDDINGS_API_KEY", default = "")]
    pub api_key: String,
    /// The length of the vectors stored; must match the `snippets.embedding` column.
    #[env("EMBEDDINGS_DIMENSIONS", default = 768)]
    pub dimensions: usize,
    /// Sent as `dimensions` for a Matryoshka model that shortens its vectors on request (Qwen3
    /// embedding); 0 leaves it out and takes the model's own length.
    #[env("EMBEDDINGS_REQUEST_DIMENSIONS", default = 0)]
    pub request_dimensions: u32,
    #[env("EMBEDDINGS_BATCH_SIZE", default = 32)]
    pub batch_size: usize,
    /// Per `embed` call, all of its batches together; indexing sends one batch per call. CPU
    /// servers take seconds per batch.
    #[env("EMBEDDINGS_TIMEOUT_SECONDS", default = 120)]
    pub timeout_seconds: u64,
    /// How long one embed step embeds before its run gives the worker to the runs waiting behind
    /// it, far under the queue's hour per job, which ends a step still running.
    #[env("EMBEDDINGS_SLICE_SECONDS", default = 600)]
    pub slice_seconds: u64,
    /// Per query embedding, for `query-docs` and `/api/v2/context`: under the request's 30
    /// seconds, so a slow server answers as this error rather than the request timing out.
    #[env("EMBEDDINGS_QUERY_TIMEOUT_SECONDS", default = 20)]
    pub query_timeout_seconds: u64,
    /// nomic-embed-text expects task prefixes (`search_document: `, `search_query: `); Qwen3 embedding
    /// wants an `Instruct: ...\nQuery: ` on queries only; set both empty for models that need none.
    #[env("EMBEDDINGS_DOCUMENT_PREFIX", default = "search_document: ")]
    pub document_prefix: String,
    #[env("EMBEDDINGS_QUERY_PREFIX", default = "search_query: ")]
    pub query_prefix: String,
}

impl Embeddings {
    pub fn current() -> Embeddings {
        laravel::config().section::<Embeddings>().clone()
    }
}
