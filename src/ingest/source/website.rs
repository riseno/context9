//! A documentation website, crawled breadth first from its start page within the start's
//! directory, as its robots.txt allows.

use std::time::{Duration, Instant};

use context9_parser::{Format, html_links, html_meta, markdown_links};
use laravel::workflow;
use laravel_crawler::{Frontier, Position, Refused, Robots, Scope, Url, normalize, parse_sitemap};

use crate::config::ingest::Ingest;
use crate::ingest::net::{self, Page};
use crate::ingest::source::Fetch;
use crate::ingest::source::pages::{Budget, PageStore, shorten};
use crate::models::Library;

const AGENT: &str = "context9bot";
const MAX_CRAWL_DELAY_SECONDS: f64 = 10.0;
/// Sitemaps read from one sitemap index.
const MAX_CHILD_SITEMAPS: usize = 20;

// ponytail: the crawl is sequential and single-origin; robots.txt and sitemaps are fetched
// without the crawl delay.
pub async fn fetch_website(library: &Library) -> laravel::Result<Fetch> {
    let config = Ingest::current();
    let (start, _) = net::check_url(&library.repo_url).await.map_err(workflow::fatal)?;
    let robots = robots(&start, config.max_file_bytes).await?;
    if !robots.allowed(&start[Position::BeforePath..]) {
        return Err(workflow::fatal(laravel::Error::msg(format!(
            "robots.txt does not allow crawling {}",
            start.path()
        ))));
    }
    let mut budget = Budget::from_config();
    if let Some(seconds) = robots.crawl_delay() {
        budget.delay = budget
            .delay
            .max(Duration::from_secs_f64(seconds.min(MAX_CRAWL_DELAY_SECONDS)));
    }
    let deadline = budget.deadline;
    let mut crawl = Crawl {
        scope: Scope::new(&start),
        frontier: Frontier::new(budget.max_pages, config.crawl_max_depth),
        store: PageStore::new(budget)?,
        robots,
        start,
        unsupported: 0,
        limit: None,
    };
    let _ = crawl.frontier.push(crawl.start.clone(), 0);
    for url in sitemap_urls(&crawl.start, &crawl.robots, config.max_file_bytes, deadline).await {
        crawl.enqueue(&crawl.start.clone(), url.as_str(), 0);
    }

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
    fn visit(&mut self, requested: &Url, page: Page, depth: usize) -> laravel::Result<()> {
        if page.url.origin() != self.start.origin() {
            self.store.warn(format!(
                "skipped {}: redirected off the site",
                shorten(requested.as_str())
            ));
            return Ok(());
        }
        let text = String::from_utf8_lossy(&page.body);
        let mime = page.content_type.as_deref().unwrap_or_default();
        let (format, links) = match mime.split(';').next().unwrap_or_default().trim() {
            "text/html" | "application/xhtml+xml" => (Format::Html, html_links(&text)),
            "text/markdown" | "text/x-markdown" => (Format::Md, markdown_links(&text)),
            _ => {
                self.unsupported += 1;
                return Ok(());
            }
        };
        self.store.save(&page, format)?;
        for link in links {
            self.enqueue(&page.url, &link, depth + 1);
        }
        Ok(())
    }

    /// Queues `href` when the scope and robots.txt admit it.
    fn enqueue(&mut self, base: &Url, href: &str, depth: usize) {
        let Some(url) = normalize(base, href) else { return };
        if !self.scope.admits(&url) || !self.robots.allowed(&url[Position::BeforePath..]) {
            return;
        }
        if let Err(refused @ (Refused::Full | Refused::TooDeep)) = self.frontier.push(url, depth) {
            self.limit.get_or_insert(refused);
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
        })
    }
}

/// 4xx (none there) allows everything; 5xx or no answer refuses the crawl.
async fn robots(start: &Url, max_bytes: u64) -> laravel::Result<Robots> {
    let url = start.join("/robots.txt")?;
    match net::get(url.as_str(), max_bytes).await {
        Ok(Ok(page)) => Ok(Robots::parse(&String::from_utf8_lossy(&page.body), AGENT)),
        Ok(Err(status)) if (400..500).contains(&status) => Ok(Robots::allow_all()),
        _ => Err(workflow::fatal(laravel::Error::msg(
            "robots.txt is unavailable; not crawling",
        ))),
    }
}

/// The pages the robots.txt sitemaps on the start's host list (else `/sitemap.xml`), with one
/// level of sitemap index, read until the crawl's deadline. Sitemaps that fail to load are left out.
async fn sitemap_urls(start: &Url, robots: &Robots, max_bytes: u64, deadline: Instant) -> Vec<Url> {
    let declared: Vec<Url> = robots
        .sitemaps()
        .iter()
        .filter_map(|location| normalize(start, location))
        .filter(|url| url.origin() == start.origin())
        .collect();
    let mut pending = match declared.is_empty() {
        true => start.join("/sitemap.xml").into_iter().collect(),
        false => declared,
    };
    let mut urls = Vec::new();
    let mut children = 0;
    while let Some(location) = pending.pop().filter(|_| Instant::now() < deadline) {
        let Ok(Ok(page)) = net::get(location.as_str(), max_bytes).await else {
            continue;
        };
        let sitemap = parse_sitemap(&String::from_utf8_lossy(&page.body));
        urls.extend(sitemap.urls.iter().filter_map(|url| normalize(start, url)));
        for child in sitemap.sitemaps.iter().filter_map(|url| normalize(start, url)) {
            if children < MAX_CHILD_SITEMAPS && child.origin() == start.origin() {
                children += 1;
                pending.push(child);
            }
        }
    }
    urls
}
