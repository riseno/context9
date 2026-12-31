//! Fetched pages written to a scratch directory, within one budget shared by a run's requests.

use std::time::{Duration, Instant};

use context9_parser::Format;
use laravel::http::client::reqwest::Url;
use laravel::task;
use sha2::{Digest, Sha256};

use crate::config::ingest::Ingest;
use crate::ingest::git::{self, Checkout};
use crate::ingest::net::{self, Page};
use crate::ingest::source::DocFile;
use crate::models::Library;

const MAX_WARNINGS: usize = 20;

pub struct Budget {
    /// Requests, the first included.
    pub max_pages: usize,
    /// Bytes of the pages kept.
    pub max_bytes: u64,
    /// Bytes of one page.
    pub max_page_bytes: u64,
    /// Checked before each request.
    pub deadline: Instant,
    /// The pause between two requests.
    pub delay: Duration,
}

impl Budget {
    /// The crawl's budget within the library's caps ([`Ingest::for_library`]), so a crawl stops
    /// with a warning where the run would otherwise be refused.
    pub fn for_library(library: &Library) -> Budget {
        let config = Ingest::for_library(library);
        Budget {
            max_pages: config.crawl_max_pages.min(config.max_files),
            max_bytes: config.max_total_bytes,
            max_page_bytes: config.max_file_bytes,
            deadline: Instant::now() + Duration::from_secs(config.crawl_max_seconds),
            delay: Duration::from_millis(config.crawl_delay_ms),
        }
    }
}

/// Writes fetched pages into a scratch directory as `DocFile`s, enforcing the budget.
pub struct PageStore {
    /// Owns the scratch directory, so it is removed however the run ends.
    checkout: Checkout,
    /// Each with the SHA-256 of its content.
    files: Vec<(DocFile, [u8; 32])>,
    bytes: u64,
    pages: usize,
    budget: Budget,
    last_request: Option<Instant>,
    /// The limit that ended the crawl.
    exhausted: Option<&'static str>,
    warnings: Vec<String>,
}

impl PageStore {
    pub fn new(budget: Budget) -> laravel::Result<PageStore> {
        let config = Ingest::current();
        let dir = git::work_dir(&config).join(laravel::str::ulid().to_string().to_lowercase());
        std::fs::create_dir_all(&dir)?;
        Ok(PageStore {
            checkout: Checkout {
                dir,
                commit_sha: String::new(),
                docs_oid: None,
                ref_name: String::new(),
                left_out_config: Vec::new(),
                fallback: false,
                rst_text_roots: Vec::new(),
                doc_paths: Vec::new(),
                versioned_folders: Vec::new(),
                warnings: Vec::new(),
                skipped_formats: Default::default(),
            },
            files: Vec::new(),
            bytes: 0,
            pages: 0,
            budget,
            last_request: None,
            exhausted: None,
            warnings: Vec::new(),
        })
    }

    /// The first page of a run, which no budget refuses. A refusal fails the run; a network
    /// failure leaves it to the step's next try.
    pub async fn fetch_first(&mut self, url: &str) -> laravel::Result<Page> {
        self.request(url).await.map_err(net::fatal_if_refused)
    }

    /// Waits out the delay, then fetches `url` within the page cap. `None` and a
    /// warning when the budget is spent or the fetch fails.
    pub async fn get(&mut self, url: &str) -> Option<Page> {
        match self.try_get(url).await? {
            Ok(page) => Some(page),
            Err(error) => {
                self.warn(format!("skipped {}: {error}", shorten(url)));
                None
            }
        }
    }

    /// Like [`PageStore::get`], but a failed fetch is returned rather than warned about.
    pub async fn try_get(&mut self, url: &str) -> Option<laravel::Result<Page>> {
        if self.exhausted.is_none() && self.pages >= self.budget.max_pages {
            self.exhaust("page limit reached");
        }
        if self.spent() {
            return None;
        }
        Some(self.request(url).await)
    }

    /// Whether the budget is spent. The deadline is checked here too, so work between requests
    /// stops at it.
    pub fn spent(&mut self) -> bool {
        if self.exhausted.is_none() && Instant::now() >= self.budget.deadline {
            self.exhaust("time limit reached");
        }
        self.exhausted.is_some()
    }

    // ponytail: sequential fetching; raise concurrency only with a per-host limiter.
    async fn request(&mut self, url: &str) -> laravel::Result<Page> {
        if let Some(last) = self.last_request {
            task::sleep(self.budget.delay.saturating_sub(last.elapsed())).await;
        }
        self.last_request = Some(Instant::now());
        self.pages += 1;
        net::fetch(url, self.budget.max_page_bytes).await
    }

    /// Stores `page.body` as `{host}{path}`, linked to the page's URL. A page already stored is
    /// skipped; one past the byte budget ends the crawl.
    pub fn save(&mut self, page: &Page, format: Format) -> laravel::Result<()> {
        let mut url = page.url.clone();
        url.set_fragment(None);
        let path = page_path(&url);
        if self.files.iter().any(|(file, _)| file.path == path) {
            return Ok(());
        }
        let bytes = page.body.len() as u64;
        if self.bytes + bytes > self.budget.max_bytes {
            self.exhaust("size limit reached");
            return Ok(());
        }
        // Named by position, so nothing in the URL reaches the file system.
        let abs = self.checkout.dir.join(self.files.len().to_string());
        std::fs::write(&abs, &page.body)?;
        self.bytes += bytes;
        let file = DocFile {
            path,
            abs,
            bytes,
            format,
            url: Some(url.into()),
        };
        self.files.push((file, Sha256::digest(&page.body).into()));
        Ok(())
    }

    pub fn warn(&mut self, warning: String) {
        match self.warnings.len() {
            ..MAX_WARNINGS => self.warnings.push(warning),
            MAX_WARNINGS => self.warnings.push("more pages were skipped; not shown".to_owned()),
            _ => {}
        }
    }

    fn exhaust(&mut self, reason: &'static str) {
        self.exhausted = Some(reason);
        self.warn(format!("{reason}; the remaining pages were skipped"));
    }

    /// The scratch directory with its files sorted by path and a `commit_sha` that digests their
    /// paths and contents, so unchanged pages give the same SHA.
    pub fn finish(self) -> (Checkout, Vec<DocFile>, Vec<String>) {
        let mut files = self.files;
        files.sort_by(|(a, _), (b, _)| a.path.cmp(&b.path));
        let mut digest = Sha256::new();
        for (file, hash) in &files {
            digest.update(file.path.as_bytes());
            digest.update([0]);
            digest.update(hash);
        }
        let mut checkout = self.checkout;
        checkout.commit_sha = hex::encode(digest.finalize());
        (
            checkout,
            files.into_iter().map(|(file, _)| file).collect(),
            self.warnings,
        )
    }
}

fn page_path(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.query() {
        Some(query) => format!("{host}{}?{query}", url.path()),
        None => format!("{host}{}", url.path()),
    }
}

/// The media type of a `Content-Type` header, without parameters, lowercase.
pub fn media_type(content_type: Option<&str>) -> String {
    let essence = content_type.unwrap_or_default().split(';').next().unwrap_or_default();
    essence.trim().to_ascii_lowercase()
}

/// A URL fit for a warning: at most 200 characters.
pub(crate) fn shorten(url: &str) -> String {
    url.chars().take(200).collect()
}
