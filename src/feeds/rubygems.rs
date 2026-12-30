//! RubyGems' versions file: one line per push or yank, appended to until the file is rebuilt. The
//! cursor is the byte offset read up to.

use async_trait::async_trait;
use laravel::http::client;

use super::{Feed, Limits, Pulled, Release, fetch};
use crate::ingest::net;

const VERSIONS: &str = "https://rubygems.org/versions";

pub struct Rubygems;

#[async_trait]
impl Feed for Rubygems {
    fn name(&self) -> &'static str {
        "rubygems"
    }

    async fn pull(&self, cursor: Option<&str>, etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let offset: Option<u64> = cursor.map(str::parse).transpose()?;
        // `identity` here and below: the offset counts the file's own bytes.
        let mut head = client::head(VERSIONS).header("accept-encoding", "identity");
        if offset.is_some()
            && let Some(etag) = etag
        {
            head = head.header("if-none-match", etag);
        }
        let (status, length, new_etag) = fetch("RubyGems", head, Some(304), limits, async |response| {
            let header = |name| response.header(name).map(str::to_owned);
            Ok((response.status().as_u16(), header("content-length"), header("etag")))
        })
        .await?;
        if status == 304
            && let Some(offset) = offset
        {
            return Ok(pulled(Vec::new(), offset, etag.map(str::to_owned), true));
        }
        let length: u64 = length
            .and_then(|length| length.parse().ok())
            .ok_or_else(|| laravel::Error::msg("RubyGems named no length"))?;
        let Some(offset) = offset else {
            return Ok(pulled(Vec::new(), length, new_etag, true));
        };
        // ponytail: a rebuild that leaves the file longer than the offset goes unseen, and is read
        // from mid-file: a few needless checks. Compare the byte before the offset if it matters.
        if length < offset {
            tracing::info!(
                offset,
                length,
                "RubyGems rebuilt its versions file: starting at its end"
            );
            return Ok(pulled(Vec::new(), length, new_etag, true));
        }
        if length == offset {
            return Ok(pulled(Vec::new(), offset, new_etag, true));
        }

        let max_bytes = limits.max_bytes.max(1);
        let range = format!("bytes={offset}-{}", offset.saturating_add(max_bytes - 1));
        let request = client::get(VERSIONS)
            .header("accept-encoding", "identity")
            .header("range", range);
        let body = fetch("RubyGems", request, None, limits, async |response| {
            // A 200 is the whole file, not the lines appended since.
            if response.status().as_u16() != 206 {
                return Err(laravel::Error::msg("RubyGems ignored the range"));
            }
            net::body_within(response, max_bytes).await
        })
        .await?;

        let mut releases = Vec::new();
        let mut next = offset;
        for line in body.split_inclusive(|&byte| byte == b'\n') {
            if !line.ends_with(b"\n") || releases.len() >= limits.max_events.max(1) {
                break;
            }
            next += line.len() as u64;
            releases.extend(release(&String::from_utf8_lossy(line)));
        }
        if next == offset && body.len() as u64 >= max_bytes {
            return Err(laravel::Error::msg(format!(
                "RubyGems' versions file holds no whole line in {max_bytes} bytes"
            )));
        }
        // Short of the end, the next pull must not be answered "not modified".
        let caught_up = next >= length;
        Ok(pulled(releases, next, new_etag.filter(|_| caught_up), caught_up))
    }
}

fn pulled(releases: Vec<Release>, offset: u64, etag: Option<String>, caught_up: bool) -> Pulled {
    Pulled {
        releases,
        cursor: offset.to_string(),
        etag,
        caught_up,
        states: Vec::new(),
    }
}

/// `name v1,v2 checksum`: the last version that is not a yank (`-v`).
fn release(line: &str) -> Option<Release> {
    let mut fields = line.split_ascii_whitespace();
    let name = fields.next()?;
    let version = fields.next()?.split(',').rfind(|version| !version.starts_with('-'))?;
    Some(Release {
        registry: "rubygems",
        name: name.to_owned(),
        version: version.to_owned(),
    })
}
