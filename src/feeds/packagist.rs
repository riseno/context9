//! Packagist's metadata changes: the packages whose files changed since a timestamp, in tenths of
//! a millisecond.

use async_trait::async_trait;
use laravel::http::client;
use serde::Deserialize;

use super::{Feed, Limits, Pulled, Release, fetch};
use crate::ingest::net;

const CHANGES: &str = "https://packagist.org/metadata/changes.json";

pub struct Packagist;

#[derive(Deserialize)]
struct Changes {
    /// Absent from the answer to a request without `since`.
    #[serde(default)]
    actions: Vec<Action>,
    timestamp: u64,
}

#[derive(Deserialize)]
struct Action {
    #[serde(rename = "type")]
    kind: String,
    package: String,
    /// In seconds, oldest first.
    time: u64,
}

#[async_trait]
impl Feed for Packagist {
    fn name(&self) -> &'static str {
        "packagist"
    }

    async fn pull(&self, cursor: Option<&str>, _etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let changes = changes(cursor, limits).await?;
        // Its change log reaches back a day: asked for more, it answers `resync`.
        let gap = changes.actions.iter().any(|action| action.kind == "resync");
        let mut updates: Vec<Action> = changes
            .actions
            .into_iter()
            .filter(|action| action.kind == "update")
            .collect();
        let mut next = changes.timestamp;
        let mut caught_up = true;
        // Cut after a whole second: the cursor then moves past it even when one second holds more
        // than `max_events`.
        if let Some(last) = updates
            .get(limits.max_events.saturating_sub(1))
            .map(|action| action.time)
        {
            let end = updates.partition_point(|action| action.time <= last);
            if end < updates.len() {
                updates.truncate(end);
                next = last * 10_000 + 9_999;
                caught_up = false;
            }
        }
        let releases = updates
            .into_iter()
            .map(|action| Release {
                registry: "packagist",
                // `name~dev` is the file of the package's branches.
                name: action.package.trim_end_matches("~dev").to_owned(),
                version: format!("@{}", action.time),
            })
            .collect();
        Ok(Pulled {
            releases,
            cursor: next.to_string(),
            etag: None,
            caught_up,
            states: Vec::new(),
            gap,
        })
    }
}

/// Without a `cursor` Packagist answers 400, naming the timestamp to start from.
async fn changes(cursor: Option<&str>, limits: &Limits) -> laravel::Result<Changes> {
    let url = match cursor {
        Some(since) => format!("{CHANGES}?since={since}"),
        None => CHANGES.to_owned(),
    };
    let also: &[u16] = if cursor.is_none() { &[400] } else { &[] };
    fetch("Packagist", client::get(url), also, limits, async |response| {
        Ok(serde_json::from_slice(
            &net::body_within(response, limits.max_bytes).await?,
        )?)
    })
    .await
}
