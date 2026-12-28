use laravel::config::Section;

/// What each class of caller may ask of the public routes: anonymous callers per client network,
/// key holders per key, and ceilings no number of keys lifts (`docs/CONTRACT.md`, "Limits").
#[derive(Clone, Debug, Section)]
pub struct Limits {
    /// Calls a minute to each of `/v2/libs/search`, `/v2/context`, `/v2/feedback` and `/mcp`.
    #[env("LIMIT_ANON_PER_MINUTE", default = 60)]
    pub anon_per_minute: u32,
    #[env("LIMIT_KEY_PER_MINUTE", default = 600)]
    pub key_per_minute: u32,
    /// On-demand lookups a key may start an hour, in place of its network's
    /// `ONDEMAND_PER_IP_PER_HOUR`.
    #[env("ONDEMAND_PER_KEY_PER_HOUR", default = 30)]
    pub ondemand_key_per_hour: u32,
    /// On-demand lookups everyone together may start a day, besides `ONDEMAND_GLOBAL_PER_HOUR`.
    #[env("ONDEMAND_GLOBAL_PER_DAY", default = 30)]
    pub ondemand_daily_global: u32,
    /// Libraries one user may submit a day.
    #[env("LIMIT_SUBMISSIONS_PER_DAY", default = 5)]
    pub submissions_per_day: u32,
    /// Reports one user may send a day.
    #[env("LIMIT_REPORTS_PER_DAY", default = 5)]
    pub reports_per_day: u32,
    /// How long the response cache keeps an answer of `/v2/context`; 0 keeps none.
    #[env("CACHE_RESPONSE_SECONDS", default = 3600)]
    pub cache_response_seconds: u64,
    /// The most answers the response cache holds, whatever the cache store.
    #[env("CACHE_RESPONSE_MAX_ENTRIES", default = 5000)]
    pub cache_response_max_entries: u64,
    /// Query embeddings that may run at once; a query that finds none free is answered from full
    /// text (`retrieval::shed`).
    #[env("SHED_EMBED_PERMITS", default = 2)]
    pub shed_embed_permits: usize,
    /// Above this p95 of the last 20 query embeddings, in milliseconds, queries are answered from
    /// full text for 30 seconds.
    #[env("SHED_EMBED_P95_MS", default = 8000)]
    pub shed_embed_p95_ms: u64,
    /// Libraries the server holds at most, counting every one but those disallowed, moved or whose
    /// first run failed with nothing served; a lookup or an approval that would add one more is
    /// turned away. 0 sets no cap.
    #[env("LIBRARY_CAP", default = 0)]
    pub library_cap: u64,
    /// Of the libraries, those lookups and registry-named submissions added that no operator
    /// approved: their own share, so they never fill `LIBRARY_CAP` against an approval. 0 sets none.
    #[env("ONDEMAND_LIBRARY_CAP", default = 100)]
    pub ondemand_library_cap: u64,
    /// The tokens query embeddings may spend a day (UTC), after which queries are answered from full
    /// text; index runs are not counted, so they never wait for it. 0 sets no budget.
    #[env("QUERY_EMBED_TOKENS_PER_DAY", default = 2_000_000)]
    pub query_embed_tokens_per_day: u64,
    /// Requests in flight past which an anonymous one is turned away with a 503; one with a key
    /// is let in up to twice this.
    #[env("SHED_MAX_INFLIGHT", default = 64)]
    pub shed_max_inflight: usize,
}

impl Limits {
    pub fn current() -> Limits {
        laravel::config().section::<Limits>().clone()
    }
}
