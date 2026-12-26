//! A documentation website, crawled breadth first from its start page within the start's
//! directory, as its robots.txt allows.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use context9_parser::{Format, html_links, html_meta, markdown_links};
use laravel::workflow;
use laravel_crawler::{Frontier, Position, Refused, Robots, Scope, Url, normalize, parse_sitemap};

use crate::config::ingest::Ingest;
use crate::ingest::net::{self, Page};
use crate::ingest::source::Fetch;
use crate::ingest::source::pages::{Budget, PageStore, media_type, shorten};
use crate::models::Library;

const AGENT: &str = "context9bot";
const MAX_CRAWL_DELAY_SECONDS: f64 = 10.0;
/// Sitemaps read from one sitemap index.
const MAX_CHILD_SITEMAPS: usize = 20;

// ponytail: the crawl is sequential and single-origin; robots.txt is fetched without the crawl delay.
pub async fn fetch_website(library: &Library) -> laravel::Result<Fetch> {
    let config = Ingest::current();
    let (start, _) = net::check_url(&library.repo_url).await.map_err(net::fatal_if_refused)?;
    crawl(&start, Budget::for_library(library), &config).await
}

/// The pages from `start` within its directory and origin, as robots.txt allows, within `budget`.
pub async fn crawl(start: &Url, mut budget: Budget, config: &Ingest) -> laravel::Result<Fetch> {
    let robots = robots(start, config.max_file_bytes).await?;
    if !robots.allowed(&start[Position::BeforePath..]) {
        return Err(workflow::fatal(laravel::Error::msg(format!(
            "robots.txt does not allow crawling {}",
            start.path()
        ))));
    }
    if let Some(seconds) = robots.crawl_delay() {
        budget.delay = budget
            .delay
            .max(Duration::from_secs_f64(seconds.min(MAX_CRAWL_DELAY_SECONDS)));
    }
    let mut crawl = Crawl {
        scope: Scope::new(start),
        frontier: Frontier::new(budget.max_pages, config.crawl_max_depth),
        store: PageStore::new(budget)?,
        robots,
        start: start.clone(),
        unsupported: 0,
        limit: None,
    };
    let _ = crawl.frontier.push(crawl.start.clone(), 0);
    crawl.queue_sitemaps().await;

    let first = crawl
        .frontier
        .pop()
        .map(|(url, _)| url)
        .unwrap_or_else(|| crawl.start.clone());
    let page = crawl.store.fetch_first(first.as_str()).await?;
    let meta = html_meta(&String::from_utf8_lossy(&page.body));
    crawl.visit(&first, page, 0)?;
    while let Some((url, depth)) = crawl.frontier.pop() {
        if let Some(page) = crawl.store.get(url.as_str()).await {
            crawl.visit(&url, page, depth)?;
        }
    }
    crawl.finish(meta.title, meta.description)
}

struct Crawl {
    start: Url,
    scope: Scope,
    robots: Robots,
    frontier: Frontier,
    store: PageStore,
    unsupported: usize,
    /// The frontier limit that turned a link away first.
    limit: Option<Refused>,
}

impl Crawl {
    /// Queues the pages that the robots.txt sitemaps on the start's host list (else `/sitemap.xml`),
    /// with one level of sitemap index. Each sitemap is read once, as a request within the crawl's
    /// budget, until the frontier is full; one that fails to load is left out.
    async fn queue_sitemaps(&mut self) {
        let start = self.start.clone();
        let declared: VecDeque<Url> = self
            .robots
            .sitemaps()
            .iter()
            .filter_map(|location| normalize(&start, location))
            .filter(|url| url.origin() == start.origin())
            .collect();
        let mut pending = match declared.is_empty() {
            true => start.join("/sitemap.xml").into_iter().collect(),
            false => declared,
        };
        let mut read = HashSet::new();
        let mut children = 0;
        while let Some(location) = pending.pop_front().filter(|_| self.limit != Some(Refused::Full)) {
            if !read.insert(location.clone()) {
                continue;
            }
            let Some(fetched) = self.store.try_get(location.as_str()).await else {
                break;
            };
            let Ok(page) = fetched else { continue };
            let sitemap = parse_sitemap(&String::from_utf8_lossy(&page.body));
            for url in &sitemap.urls {
                if self.limit == Some(Refused::Full) {
                    break;
                }
                self.enqueue(&start, url, 0);
            }
            for child in sitemap.sitemaps.iter().filter_map(|url| normalize(&start, url)) {
                if children < MAX_CHILD_SITEMAPS && child.origin() == start.origin() {
                    children += 1;
                    pending.push_back(child);
                }
            }
        }
    }

    fn visit(&mut self, requested: &Url, page: Page, depth: usize) -> laravel::Result<()> {
        if page.url.origin() != self.start.origin() {
            self.store.warn(format!(
                "skipped {}: redirected off the site",
                shorten(requested.as_str())
            ));
            return Ok(());
        }
        if page.url != *requested
            && (!self.scope.admits(&page.url) || !self.robots.allowed(&page.url[Position::BeforePath..]))
        {
            self.store.warn(format!(
                "skipped {}: redirected out of the crawl's directory or robots.txt rules",
                shorten(requested.as_str())
            ));
            return Ok(());
        }
        let text = String::from_utf8_lossy(&page.body);
        let (format, links) = match media_type(page.content_type.as_deref()).as_str() {
            "text/html" | "application/xhtml+xml" => (Format::Html, html_links(&text)),
            "text/markdown" | "text/x-markdown" => (Format::Md, markdown_links(&text)),
            _ => {
                self.unsupported += 1;
                return Ok(());
            }
        };
        self.store.save(&page, format)?;
        for link in links {
            if self.store.spent() {
                break;
            }
            self.enqueue(&page.url, &link, depth + 1);
        }
        Ok(())
    }

    /// Queues `href` when the scope, the frontier and robots.txt admit it, robots.txt last as its
    /// rules cost the most to match.
    fn enqueue(&mut self, base: &Url, href: &str, depth: usize) {
        let Some(url) = normalize(base, href) else { return };
        if !self.scope.admits(&url) {
            return;
        }
        match self.frontier.check(&url, depth) {
            Ok(()) if self.robots.allowed(&url[Position::BeforePath..]) => {
                let _ = self.frontier.push(url, depth);
            }
            Err(refused @ (Refused::Full | Refused::TooDeep)) => {
                self.limit.get_or_insert(refused);
            }
            _ => {}
        }
    }

    fn finish(mut self, title: Option<String>, description: Option<String>) -> laravel::Result<Fetch> {
        match self.limit {
            Some(Refused::Full) => self
                .store
                .warn("page limit reached; the remaining pages were skipped".to_owned()),
            Some(Refused::TooDeep) => self
                .store
                .warn("depth limit reached; deeper pages were skipped".to_owned()),
            _ => {}
        }
        if self.unsupported > 0 {
            self.store.warn(format!(
                "{} page(s) are neither HTML nor Markdown; skipped",
                self.unsupported
            ));
        }
        let (checkout, files, warnings) = self.store.finish();
        Ok(Fetch {
            checkout,
            files,
            title,
            description,
            license: None,
            config: None,
            warnings,
            attached: Vec::new(),
        })
    }
}

/// 4xx (none there) allows everything; 5xx or no answer refuses the crawl, and a refused URL
/// refuses it for good.
async fn robots(start: &Url, max_bytes: u64) -> laravel::Result<Robots> {
    let url = start.join("/robots.txt")?;
    match net::get(url.as_str(), max_bytes).await {
        Ok(Ok(page)) => Ok(Robots::parse(&String::from_utf8_lossy(&page.body), AGENT)),
        Ok(Err(status)) if (400..500).contains(&status) => Ok(Robots::allow_all()),
        Err(error) if error.is::<net::Refused>() => Err(net::fatal_if_refused(error)),
        // The step tries again: a robots.txt that does not answer now may answer later.
        _ => Err(laravel::Error::msg("robots.txt is unavailable; not crawling")),
    }
}
