use laravel::config::Section;

/// A cross-encoder that reorders the best-ranked snippets: Text Embeddings Inference's `/rerank`
/// (compose profile `rerank`). Off unless the operator turns it on.
#[derive(Clone, Section)]
pub struct Rerank {
    #[env("RERANK_ENABLED", default = false)]
    pub enabled: bool,
    #[env("RERANK_URL", default = "http://127.0.0.1:8080")]
    pub url: String,
    /// The best-ranked snippets sent to be reordered; the rest keep their order after them.
    #[env("RERANK_TOP_N", default = 30)]
    pub top_n: usize,
    /// Past this the query is answered in the order it had.
    #[env("RERANK_TIMEOUT_MS", default = 1500)]
    pub timeout_ms: u64,
    /// Calls waiting on the reranker at once; a query beyond them is answered without it.
    #[env("RERANK_MAX_IN_FLIGHT", default = 2)]
    pub max_in_flight: usize,
}

impl Rerank {
    pub fn current() -> Rerank {
        laravel::config().section::<Rerank>().clone()
    }
}
