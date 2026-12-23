use laravel::config::Section;

/// An OpenAI-compatible chat model that writes titles and descriptions for weak snippets,
/// registered as the AI provider `enrichment` only when enabled. Off until M4's eval decides.
#[derive(Clone, Section)]
pub struct Enrichment {
    #[env("ENRICH_ENABLED", default = false)]
    pub enabled: bool,
    /// Base URL of the OpenAI-compatible API; requests go to `{url}/chat/completions`.
    #[env("ENRICH_URL", default = "http://127.0.0.1:11434/v1")]
    pub url: String,
    #[env("ENRICH_API_KEY", default = "")]
    pub api_key: String,
    #[env("ENRICH_MODEL", default = "llama3.2")]
    pub model: String,
    /// Snippets one run enriches at most.
    #[env("ENRICH_MAX_SNIPPETS", default = 500)]
    pub max_snippets: usize,
    /// Per snippet.
    #[env("ENRICH_TIMEOUT_SECONDS", default = 60)]
    pub timeout_seconds: u64,
}

impl Enrichment {
    pub fn current() -> Enrichment {
        laravel::config().section::<Enrichment>().clone()
    }
}
