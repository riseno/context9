//! The Go module index: every module version the proxy first saw since a timestamp.

use std::time::Instant;

use async_trait::async_trait;
use laravel::http::client;
use serde::Deserialize;

use super::{Feed, Limits, Pulled, Release, fetch};
use crate::ingest::net;

const INDEX: &str = "https://index.golang.org/index";
/// The most lines the index answers with.
const PAGE: usize = 2000;

pub struct Golang;

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Line {
    path: String,
    version: String,
    timestamp: String,
}

#[async_trait]
impl Feed for Golang {
    fn name(&self) -> &'static str {
        "go"
    }

    async fn pull(&self, cursor: Option<&str>, _etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let started = Instant::now();
        let mut next = cursor.map_or_else(|| laravel::now().timestamp().to_string(), str::to_owned);
        let mut releases: Vec<Release> = Vec::new();
        let caught_up = loop {
            // `since` includes its own line, so a page of one would never move, and a later page
            // needs one line more than there is room for.
            let room = limits.max_events.saturating_sub(releases.len());
            let limit = room.saturating_add(usize::from(!releases.is_empty())).clamp(2, PAGE);
            let left = Limits {
                max_seconds: limits.max_seconds.saturating_sub(started.elapsed().as_secs()).max(1),
                ..*limits
            };
            let (read, lines) = match page(&next, limit, &left).await {
                Ok(page) => page,
                Err(error) if releases.is_empty() => return Err(error),
                // What was read is kept; the next pull meets the failure first.
                Err(error) => {
                    tracing::warn!(%error, "the Go index stopped answering part way");
                    break false;
                }
            };
            let since = next.clone();
            if let Some(last) = read.last() {
                next = last.timestamp.clone();
            }
            for line in read {
                let repeated = line.timestamp == since
                    && releases
                        .iter()
                        .any(|seen| seen.name == line.path && seen.version == line.version);
                if !repeated {
                    releases.push(Release {
                        registry: "go",
                        name: line.path,
                        version: line.version,
                    });
                }
            }
            if lines < limit {
                break true;
            }
            // A page that did not move would be asked for again.
            if next == since || releases.len() >= limits.max_events || started.elapsed().as_secs() >= limits.max_seconds
            {
                break false;
            }
        };
        Ok(Pulled {
            releases,
            cursor: next,
            etag: None,
            caught_up,
            states: Vec::new(),
            gap: false,
        })
    }
}

/// The page's lines that can be read, and how many it had.
async fn page(since: &str, limit: usize, limits: &Limits) -> laravel::Result<(Vec<Line>, usize)> {
    let body = index(since, limit, limits).await?;
    let text = String::from_utf8_lossy(&body);
    let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
    let read: Vec<Line> = lines
        .iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    if read.is_empty() && !lines.is_empty() {
        return Err(laravel::Error::msg("the Go index answered no line that can be read"));
    }
    Ok((read, lines.len()))
}

async fn index(since: &str, limit: usize, limits: &Limits) -> laravel::Result<Vec<u8>> {
    let request = client::get(format!("{INDEX}?since={since}&limit={limit}"));
    fetch("the Go index", request, &[], limits, async |response| {
        net::body_within(response, limits.max_bytes).await
    })
    .await
}
