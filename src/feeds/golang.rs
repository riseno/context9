//! The Go module index: every module version the proxy first saw since a timestamp.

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
        let since = cursor.map_or_else(|| laravel::now().timestamp().to_string(), str::to_owned);
        // `since` includes its own line, so a page of one would never move.
        let limit = limits.max_events.clamp(2, PAGE);
        let body = index(&since, limit, limits).await?;
        let text = String::from_utf8_lossy(&body);
        let lines: Vec<&str> = text.lines().filter(|line| !line.is_empty()).collect();
        let read: Vec<Line> = lines
            .iter()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if read.is_empty() && !lines.is_empty() {
            return Err(laravel::Error::msg("the Go index answered no line that can be read"));
        }
        let next = read.last().map_or(since, |line| line.timestamp.clone());
        Ok(Pulled {
            releases: read
                .into_iter()
                .map(|line| Release {
                    registry: "go",
                    name: line.path,
                    version: line.version,
                })
                .collect(),
            cursor: next,
            etag: None,
            caught_up: lines.len() < limit,
            states: Vec::new(),
            gap: false,
        })
    }
}

async fn index(since: &str, limit: usize, limits: &Limits) -> laravel::Result<Vec<u8>> {
    let request = client::get(format!("{INDEX}?since={since}&limit={limit}"));
    fetch("the Go index", request, &[], limits, async |response| {
        net::body_within(response, limits.max_bytes).await
    })
    .await
}
