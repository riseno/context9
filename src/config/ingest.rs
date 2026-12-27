use std::fmt;

use laravel::config::Section;

use crate::config::ondemand::OnDemand;
use crate::models::{Library, LibraryOrigin};

/// Limits for fetching repositories to index.
#[derive(Clone, Section)]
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
    /// The most an OpenAPI spec may be; specs are often larger than a doc file.
    #[env("INGEST_MAX_SPEC_BYTES", default = 5_000_000)]
    pub max_spec_bytes: u64,
    /// Per HTTP request, redirect hops counted separately.
    #[env("INGEST_HTTP_TIMEOUT_SECONDS", default = 15)]
    pub http_timeout_seconds: u64,
    #[env("INGEST_MAX_REDIRECTS", default = 5)]
    pub max_redirects: usize,
    /// Requests one llms.txt or website run makes, the first page and sitemaps included.
    #[env("INGEST_CRAWL_MAX_PAGES", default = 200)]
    pub crawl_max_pages: usize,
    /// Links followed from a website's start page.
    #[env("INGEST_CRAWL_MAX_DEPTH", default = 3)]
    pub crawl_max_depth: usize,
    #[env("INGEST_CRAWL_MAX_SECONDS", default = 300)]
    pub crawl_max_seconds: u64,
    /// The pause between two requests to a host.
    #[env("INGEST_CRAWL_DELAY_MS", default = 500)]
    pub crawl_delay_ms: u64,
    /// A repository with fewer doc files than this, the README and examples aside, or fewer bytes
    /// of them than [`docs_site_thin_bytes`](Self::docs_site_thin_bytes), gets its docs site too.
    #[env("DOCS_SITE_THIN_FILES", default = 8)]
    pub docs_site_thin_files: usize,
    #[env("DOCS_SITE_THIN_BYTES", default = 60_000)]
    pub docs_site_thin_bytes: u64,
    /// Pages taken from a docs site; `0` crawls none.
    #[env("DOCS_SITE_MAX_PAGES", default = 120)]
    pub docs_site_max_pages: usize,
    /// Pages taken for a library switched on with `library:docs-site` while
    /// [`docs_site_max_pages`](Self::docs_site_max_pages) is `0`.
    #[env("DOCS_SITE_LIBRARY_PAGES", default = 120)]
    pub docs_site_library_pages: usize,
    /// Versions per library, `latest` included.
    #[env("INGEST_MAX_VERSIONS", default = 10)]
    pub max_versions: usize,
    /// Versioned doc folders (`docs-v3` beside `docs`) leave the default version and become
    /// versions of their own; `false` indexes them with everything else.
    #[env("INGEST_VERSIONED_FOLDERS", default = true)]
    pub versioned_folders: bool,
    /// Indexes translated pages too, which are otherwise left out where the repository has the
    /// same docs in English.
    #[env("INGEST_INDEX_TRANSLATIONS", default = false)]
    pub index_translations: bool,
    /// Release history snippets indexed per library version, the newest sections; `0` indexes none.
    #[env("INGEST_HISTORY_SNIPPETS", default = 40)]
    pub history_snippets: u64,
    /// Snippets per library across its versions and staged generations.
    #[env("INGEST_MAX_LIBRARY_SNIPPETS", default = 100_000)]
    pub max_library_snippets: u64,
    /// The bearer token for `POST /api/v2/add/repo/{provider}` and `POST /api/v2/refresh`; empty
    /// turns the routes off.
    #[env("INGEST_ADMIN_TOKEN", default = "")]
    pub admin_token: String,
    /// The secret GitHub signs webhook deliveries with; empty turns `/api/v2/webhooks/github` off.
    #[env("INGEST_WEBHOOK_SECRET", default = "")]
    pub webhook_secret: String,
}

impl Ingest {
    pub fn current() -> Ingest {
        laravel::config().section::<Ingest>().clone()
    }

    /// The limits of the library's runs: an on-demand library gets the smaller of each
    /// `INGEST_MAX_*` cap on files, bytes and snippets and its `ONDEMAND_MAX_*` one, as one
    /// lookup pays for its run.
    pub fn for_library(library: &Library) -> Ingest {
        let mut config = Ingest::current();
        if library.origin == LibraryOrigin::OnDemand {
            let on_demand = OnDemand::current();
            config.max_files = config.max_files.min(on_demand.max_files);
            config.max_total_bytes = config.max_total_bytes.min(on_demand.max_bytes);
            config.max_library_snippets = config.max_library_snippets.min(on_demand.max_snippets);
        }
        config
    }
}

/// Every field but the admin token and the webhook secret.
impl fmt::Debug for Ingest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ingest")
            .field("work_dir", &self.work_dir)
            .field("allow_local", &self.allow_local)
            .field("clone_timeout_seconds", &self.clone_timeout_seconds)
            .field("max_files", &self.max_files)
            .field("max_file_bytes", &self.max_file_bytes)
            .field("max_total_bytes", &self.max_total_bytes)
            .field("max_clone_bytes", &self.max_clone_bytes)
            .field("max_spec_bytes", &self.max_spec_bytes)
            .field("http_timeout_seconds", &self.http_timeout_seconds)
            .field("max_redirects", &self.max_redirects)
            .field("crawl_max_pages", &self.crawl_max_pages)
            .field("crawl_max_depth", &self.crawl_max_depth)
            .field("crawl_max_seconds", &self.crawl_max_seconds)
            .field("crawl_delay_ms", &self.crawl_delay_ms)
            .field("docs_site_thin_files", &self.docs_site_thin_files)
            .field("docs_site_thin_bytes", &self.docs_site_thin_bytes)
            .field("docs_site_max_pages", &self.docs_site_max_pages)
            .field("docs_site_library_pages", &self.docs_site_library_pages)
            .field("max_versions", &self.max_versions)
            .field("versioned_folders", &self.versioned_folders)
            .field("index_translations", &self.index_translations)
            .field("history_snippets", &self.history_snippets)
            .field("max_library_snippets", &self.max_library_snippets)
            .field("admin_token", &"[redacted]")
            .field("webhook_secret", &"[redacted]")
            .finish()
    }
}
