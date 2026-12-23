use laravel::config::Section;

/// Limits for fetching repositories to index.
#[derive(Debug, Clone, Section)]
pub struct Ingest {
    /// Scratch directory for checkouts, relative to the base path unless absolute.
    #[env("INGEST_WORK_DIR", default = "storage/app/ingest")]
    pub work_dir: String,
    /// Permits `file://` URLs, local paths and private hosts (tests and demos).
    #[env("INGEST_ALLOW_LOCAL", default = false)]
    pub allow_local: bool,
    #[env("INGEST_CLONE_TIMEOUT_SECONDS", default = 120)]
    pub clone_timeout_seconds: u64,
    #[env("INGEST_MAX_FILES", default = 2000)]
    pub max_files: usize,
    #[env("INGEST_MAX_FILE_BYTES", default = 1_000_000)]
    pub max_file_bytes: u64,
    #[env("INGEST_MAX_TOTAL_BYTES", default = 50_000_000)]
    pub max_total_bytes: u64,
    /// The most a clone may transfer and write to disk.
    #[env("INGEST_MAX_CLONE_BYTES", default = 200_000_000)]
    pub max_clone_bytes: u64,
    /// Per HTTP request, redirect hops counted separately.
    #[env("INGEST_HTTP_TIMEOUT_SECONDS", default = 15)]
    pub http_timeout_seconds: u64,
    #[env("INGEST_MAX_REDIRECTS", default = 5)]
    pub max_redirects: usize,
}

impl Ingest {
    pub fn current() -> Ingest {
        laravel::config().section::<Ingest>().clone()
    }
}
