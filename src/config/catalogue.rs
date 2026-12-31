use laravel::config::Section;

/// The catalogue that runs itself: discovery, its guards and the release feeds; all off by default.
#[derive(Clone, Debug, Section)]
pub struct Catalogue {
    /// Find popular libraries the catalogue lacks and queue them.
    #[env("CATALOGUE_DISCOVER", default = false)]
    pub discover: bool,
    /// Check libraries when their registry reports a release.
    #[env("CATALOGUE_FEEDS", default = false)]
    pub feeds: bool,
    /// Discovered libraries queued or indexing at once.
    #[env("CATALOGUE_MAX_INFLIGHT", default = 2)]
    pub max_inflight: u64,
    /// New libraries queued in seven days.
    #[env("CATALOGUE_MAX_PER_WEEK", default = 200)]
    pub max_per_week: u64,
    /// Embedding tokens of seven days of index runs, refreshes included, past which nothing new is
    /// queued; 0 queues no new library.
    #[env("CATALOGUE_WEEKLY_TOKENS", default = 0)]
    pub weekly_tokens: u64,
    /// Nothing new is queued while the disk at `CATALOGUE_DISK_PATH` has fewer bytes free.
    #[env("CATALOGUE_MIN_FREE_BYTES", default = 50_000_000_000)]
    pub min_free_bytes: u64,
    /// A path on the disk the database fills; empty queues nothing.
    #[env("CATALOGUE_DISK_PATH", default = "")]
    pub disk_path: String,
    /// Pages of 100 read from each registry ranking, for each sort.
    #[env("CATALOGUE_DEPTH_PAGES", default = 30)]
    pub depth_pages: u64,
    /// Discoveries in a row a library ranks too low before it is marked quiet.
    #[env("CATALOGUE_QUIET_RUNS", default = 3)]
    pub quiet_runs: u64,
    /// Too low is past this many times the places of `LIBRARY_CAP` the catalogue fills.
    #[env("CATALOGUE_QUIET_FACTOR", default = 1.5)]
    pub quiet_factor: f64,
    /// How often a library that the feeds or the head scan cover is still checked by time.
    #[env("CATALOGUE_SAFETY_NET_DAYS", default = 30)]
    pub safety_net_days: u64,
    /// One feed pull stops after this many events,
    #[env("CATALOGUE_FEED_MAX_EVENTS", default = 5000)]
    pub feed_max_events: u64,
    /// this many bytes of a response,
    #[env("CATALOGUE_FEED_MAX_BYTES", default = 8_000_000)]
    pub feed_max_bytes: u64,
    /// or this many seconds.
    #[env("CATALOGUE_FEED_MAX_SECONDS", default = 120)]
    pub feed_max_seconds: u64,
}

impl Catalogue {
    pub fn current() -> Catalogue {
        laravel::config().section::<Catalogue>().clone()
    }
}
