use laravel::config::{Env, Section};

const NOMIC: &str = "nomic-embed-text";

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
    #[env("EMBEDDINGS_MODEL", default = NOMIC.to_owned())]
    pub model: String,
    /// Sent as a bearer token when set.
    #[env("EMBEDDINGS_API_KEY", default = "")]
    pub api_key: String,
    /// The length of the vectors stored; a vector of another length is an error, never stored.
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
    /// The first attempt at a query embedding, cut short so a slow provider call (OpenRouter's
    /// took 0.3 to 11.8 s) is asked again rather than waited for; capped by the seconds above.
    #[env("EMBEDDINGS_QUERY_FIRST_TIMEOUT_MS", default = 2000)]
    pub query_first_timeout_ms: u64,
    /// The one retry after a failed first attempt, within what is left of the seconds above; 0
    /// makes no retry. The two stay under 5 s together by default.
    #[env("EMBEDDINGS_QUERY_RETRY_TIMEOUT_MS", default = 2500)]
    pub query_retry_timeout_ms: u64,
    /// How long a query's vector is kept in the process for the same query; 0 keeps none.
    #[env("EMBEDDINGS_QUERY_CACHE_SECONDS", default = 600)]
    pub query_cache_seconds: u64,
    /// The most query vectors kept; the oldest goes first.
    #[env("EMBEDDINGS_QUERY_CACHE_ENTRIES", default = 2048)]
    pub query_cache_entries: usize,
    /// nomic-embed-text expects task prefixes (`search_document: `, `search_query: `), the
    /// defaults while the model is a nomic one; another model, such as the hosted profile's
    /// qwen3-embedding-8b, whose card's `Instruct:` query prefix did not help on the eval, gets none
    /// unless they are set. An empty value counts as unset, so only the model can turn nomic's off.
    #[env(with = document_prefix_from_env, default = "")]
    pub document_prefix: String,
    #[env(with = query_prefix_from_env, default = "")]
    pub query_prefix: String,
}

fn document_prefix_from_env(env: &Env) -> Option<String> {
    prefix_from_env(env, "EMBEDDINGS_DOCUMENT_PREFIX", "search_document: ")
}

fn query_prefix_from_env(env: &Env) -> Option<String> {
    prefix_from_env(env, "EMBEDDINGS_QUERY_PREFIX", "search_query: ")
}

/// The prefix `variable` sets, else nomic's while the model is nomic-embed-text.
fn prefix_from_env(env: &Env, variable: &str, nomic: &str) -> Option<String> {
    let model = env
        .get::<String>("EMBEDDINGS_MODEL")
        .unwrap_or_else(|| NOMIC.to_owned());
    env.get(variable)
        .or_else(|| model.contains(NOMIC).then(|| nomic.to_owned()))
}

impl Embeddings {
    pub fn current() -> Embeddings {
        laravel::config().section::<Embeddings>().clone()
    }

    /// What makes vectors comparable: the model, and the length it was asked for, as
    /// `model@1024`; the bare model without `EMBEDDINGS_REQUEST_DIMENSIONS`.
    pub fn space(&self) -> String {
        match self.request_dimensions {
            0 => self.model.clone(),
            dimensions => format!("{}@{dimensions}", self.model),
        }
    }
}
