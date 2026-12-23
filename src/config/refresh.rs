use laravel::config::Section;

/// How often a version's source is checked for changes, by the library's queries in the last 30
/// days: hot every 6 hours, warm every day, cold every week.
#[derive(Clone, Debug, Section)]
pub struct Refresh {
    #[env("REFRESH_HOT_QUERIES", default = 100)]
    pub hot_queries: i64,
    #[env("REFRESH_WARM_QUERIES", default = 10)]
    pub warm_queries: i64,
    #[env("REFRESH_HOT_HOURS", default = 6)]
    pub hot_hours: u64,
    #[env("REFRESH_WARM_HOURS", default = 24)]
    pub warm_hours: u64,
    #[env("REFRESH_COLD_HOURS", default = 168)]
    pub cold_hours: u64,
    /// Versions checked per scheduled run.
    #[env("REFRESH_BATCH", default = 50)]
    pub batch: usize,
    /// A scheduled run starts no check after this many seconds.
    #[env("REFRESH_MAX_SECONDS", default = 600)]
    pub max_seconds: u64,
}

impl Refresh {
    pub fn current() -> Refresh {
        laravel::config().section::<Refresh>().clone()
    }
}
