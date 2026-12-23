//! The rules of a polite crawl, without I/O: robots.txt, sitemaps, which URLs belong to a crawl,
//! and the breadth-first queue of pages to visit.

mod robots;
mod scope;
mod sitemap;

use std::collections::{HashSet, VecDeque};

pub use robots::Robots;
pub use scope::{Scope, normalize};
pub use sitemap::{Sitemap, parse_sitemap};
pub use url::{Position, Url};

/// Why [`Frontier::push`] turned a URL away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    Seen,
    TooDeep,
    Full,
}

/// URLs to visit, breadth first, each at most once.
pub struct Frontier {
    seen: HashSet<Url>,
    queue: VecDeque<(Url, usize)>,
    max_pages: usize,
    max_depth: usize,
}

impl Frontier {
    pub fn new(max_pages: usize, max_depth: usize) -> Frontier {
        Frontier {
            seen: HashSet::new(),
            queue: VecDeque::new(),
            max_pages,
            max_depth,
        }
    }

    /// Queues `url`, found `depth` links from the start, unless [`Frontier::check`] refuses it.
    pub fn push(&mut self, url: Url, depth: usize) -> Result<(), Refused> {
        self.check(&url, depth)?;
        self.seen.insert(url.clone());
        self.queue.push_back((url, depth));
        Ok(())
    }

    /// Whether [`Frontier::push`] would queue `url`: not if it was queued before, is deeper than
    /// `max_depth`, or `max_pages` URLs were queued already.
    pub fn check(&self, url: &Url, depth: usize) -> Result<(), Refused> {
        if self.seen.contains(url) {
            return Err(Refused::Seen);
        }
        if depth > self.max_depth {
            return Err(Refused::TooDeep);
        }
        if self.seen.len() >= self.max_pages {
            return Err(Refused::Full);
        }
        Ok(())
    }

    pub fn pop(&mut self) -> Option<(Url, usize)> {
        self.queue.pop_front()
    }
}
