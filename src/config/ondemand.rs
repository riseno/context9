use std::fmt;

use laravel::config::Section;

/// Indexing a library the first time an agent asks for it.
#[derive(Clone, Section)]
pub struct OnDemand {
    #[env("ONDEMAND_ENABLED", default = false)]
    pub enabled: bool,
    /// The git hosts a found repository may be on.
    #[env("ONDEMAND_HOSTS", separator = ",", default = "github.com,gitlab.com,bitbucket.org")]
    pub hosts: Vec<String>,
    /// Library ID globs never indexed on demand; they win over `allow`.
    #[env("ONDEMAND_DENY", separator = ",")]
    pub deny: Vec<String>,
    /// When set, only library IDs matching one of these globs are indexed on demand.
    #[env("ONDEMAND_ALLOW", separator = ",")]
    pub allow: Vec<String>,
    /// Lookups an hour per client network that reach the registries; a key's are counted against
    /// the key (`Limits::ondemand_key_per_hour`) instead.
    #[env("ONDEMAND_PER_IP_PER_HOUR", default = 10)]
    pub per_ip_per_hour: u64,
    #[env("ONDEMAND_GLOBAL_PER_HOUR", default = 60)]
    pub global_per_hour: u64,
    /// On-demand versions queued or indexing at once.
    #[env("ONDEMAND_MAX_PENDING", default = 20)]
    pub max_pending: u64,
    /// The first answer's "ask again in about N seconds".
    #[env("ONDEMAND_ETA_SECONDS", default = 90)]
    pub eta_seconds: u64,
    /// The registry and search lookups of one call, all together; the registries get half.
    #[env("ONDEMAND_RESOLVE_SECONDS", default = 6)]
    pub resolve_seconds: u64,
    /// How long a name nothing was found for stays unknown.
    #[env("ONDEMAND_MISS_TTL_MINUTES", default = 60)]
    pub miss_ttl_minutes: u64,
    /// How long a rejected library ID stays rejected, unless a setting it was refused under changes.
    #[env("ONDEMAND_REJECT_TTL_HOURS", default = 24)]
    pub reject_ttl_hours: u64,
    /// How long the library a name was found to stand for, or its refusal, is remembered before
    /// the name is looked up again, so a wrong answer never sticks.
    #[env("ONDEMAND_NAME_TTL_HOURS", default = 24)]
    pub name_ttl_hours: u64,
    /// The wait after a failed first run before a lookup starts another.
    #[env("ONDEMAND_RETRY_MINUTES", default = 60)]
    pub retry_minutes: u64,
    /// A queued version untouched this long is started again.
    #[env("ONDEMAND_STALE_MINUTES", default = 15)]
    pub stale_minutes: u64,
    /// The stars every repository found on demand needs: a registry's pick, a GitHub search hit
    /// and an `/owner/name` ID's. The name stays from when only a search hit needed them.
    #[env("ONDEMAND_MIN_STARS_SEARCH", default = 100)]
    pub min_stars_search: i64,
    /// The most snippets, documentation files and bytes of them a library added on demand may
    /// hold; the `INGEST_MAX_*` cap stands where it is smaller. A first run over one withdraws the
    /// library.
    #[env("ONDEMAND_MAX_SNIPPETS", default = 5000)]
    pub max_snippets: u64,
    #[env("ONDEMAND_MAX_FILES", default = 500)]
    pub max_files: usize,
    #[env("ONDEMAND_MAX_BYTES", default = 20_000_000)]
    pub max_bytes: u64,
    /// Whether a registry homepage's llms.txt is indexed when no repository is found. Off: an
    /// llms.txt has no licence to check and may be on any host.
    #[env("ONDEMAND_LLMSTXT", default = false)]
    pub llmstxt: bool,
    /// GitHub owners whose repositories need no stars: a registry still has to name the
    /// repository (or the caller its ID), and every other check applies. Their trust score is
    /// what their stars make it.
    #[env("ONDEMAND_TRUSTED_OWNERS", separator = ",")]
    pub trusted_owners: Vec<String>,
    /// Sent to api.github.com only; without it the API allows 60 requests an hour.
    #[env("GITHUB_TOKEN", default = "")]
    pub github_token: String,
}

impl OnDemand {
    pub fn current() -> OnDemand {
        laravel::config().section::<OnDemand>().clone()
    }
}

/// Every field but the GitHub token.
impl fmt::Debug for OnDemand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OnDemand")
            .field("enabled", &self.enabled)
            .field("hosts", &self.hosts)
            .field("deny", &self.deny)
            .field("allow", &self.allow)
            .field("per_ip_per_hour", &self.per_ip_per_hour)
            .field("global_per_hour", &self.global_per_hour)
            .field("max_pending", &self.max_pending)
            .field("eta_seconds", &self.eta_seconds)
            .field("resolve_seconds", &self.resolve_seconds)
            .field("miss_ttl_minutes", &self.miss_ttl_minutes)
            .field("reject_ttl_hours", &self.reject_ttl_hours)
            .field("name_ttl_hours", &self.name_ttl_hours)
            .field("retry_minutes", &self.retry_minutes)
            .field("stale_minutes", &self.stale_minutes)
            .field("min_stars_search", &self.min_stars_search)
            .field("trusted_owners", &self.trusted_owners)
            .field("max_snippets", &self.max_snippets)
            .field("max_files", &self.max_files)
            .field("max_bytes", &self.max_bytes)
            .field("llmstxt", &self.llmstxt)
            .field("github_token", &"[redacted]")
            .finish()
    }
}
