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
    #[env("ONDEMAND_GLOBAL_PER_DAY", default = 300)]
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
}

impl Limits {
    pub fn current() -> Limits {
        laravel::config().section::<Limits>().clone()
    }
}
