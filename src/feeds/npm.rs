//! npm's replication feed: the names of the packages that changed, after a sequence number.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use laravel::http::client;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{Feed, Limits, Pulled, Release, fetch};
use crate::catalogue::packages;
use crate::ingest::net;

const REGISTRY: &str = "https://replicate.npmjs.com/registry/";
const PAGE: usize = 1000;

pub struct Npm;

#[derive(Deserialize)]
struct Root {
    update_seq: u64,
}

#[derive(Deserialize)]
struct Page {
    results: Vec<Change>,
    last_seq: u64,
}

#[derive(Deserialize)]
struct Change {
    seq: u64,
    id: String,
}

#[async_trait]
impl Feed for Npm {
    fn name(&self) -> &'static str {
        "npm"
    }

    /// Reads pages until a short one or `max_seconds`: days of changes take more than one run. Only
    /// followed packages are returned, a page being mostly others.
    async fn pull(&self, cursor: Option<&str>, _etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let Some(cursor) = cursor else {
            let root: Root = get(REGISTRY, limits).await?;
            return Ok(pulled(Vec::new(), root.update_seq, true));
        };
        let mut since: u64 = cursor.parse()?;
        let started = Instant::now();
        let mut releases = Vec::new();
        let mut seen = HashSet::new();
        let mut read_any = false;
        loop {
            let url = format!("{REGISTRY}_changes?since={since}&limit={PAGE}");
            let page: Page = match get(&url, limits).await {
                Ok(page) => page,
                // What earlier pages gave is kept; the next run asks for this one again.
                Err(error) if read_any => {
                    laravel::report(error);
                    return Ok(pulled(releases, since, false));
                }
                Err(error) => return Err(error),
            };
            read_any = true;
            let last_page = page.results.len() < PAGE;
            for change in page.results {
                if releases.len() >= limits.max_events.max(1) {
                    return Ok(pulled(releases, since, false));
                }
                since = change.seq;
                // ponytail: one query per name on the page; one query per page if catch-up is slow.
                if seen.insert(change.id.clone()) && !packages::libraries_for("npm", &change.id).await?.is_empty() {
                    releases.push(Release {
                        registry: "npm",
                        name: change.id,
                        version: format!("@{}", change.seq),
                    });
                }
            }
            since = page.last_seq;
            if last_page || started.elapsed() >= Duration::from_secs(limits.max_seconds) {
                return Ok(pulled(releases, since, last_page));
            }
        }
    }
}

fn pulled(releases: Vec<Release>, seq: u64, caught_up: bool) -> Pulled {
    Pulled {
        releases,
        cursor: seq.to_string(),
        etag: None,
        caught_up,
        states: Vec::new(),
    }
}

async fn get<T: DeserializeOwned>(url: &str, limits: &Limits) -> laravel::Result<T> {
    fetch("npm", client::get(url), None, limits, async |response| {
        Ok(serde_json::from_slice(
            &net::body_within(response, limits.max_bytes).await?,
        )?)
    })
    .await
}
