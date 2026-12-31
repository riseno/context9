//! crates.io and Maven Central name no stream of changes, so the packages some library ships are
//! asked about one by one, the longest unasked first and none within [`FRESH_HOURS`], each with the
//! etag of its last answer. Each has its own `feed_cursors` row, whose cursor is the newest version
//! seen.

use std::time::Instant;

use async_trait::async_trait;
use laravel::db;
use laravel::http::client;
use laravel::time::{Dates, ToSpan};
use serde::Deserialize;

use super::{Feed, FeedState, Limits, Pulled, Release, fetch};
use crate::ingest::net;

/// Short of a day, so that a package is asked about daily, not by every pull.
const FRESH_HOURS: i64 = 20;
/// One package's share of a pull, so that one that hangs leaves time for the rest.
const REQUEST_SECONDS: u64 = 30;
/// Failures in a row that end a pull: the registry is down.
const GIVE_UP_AFTER: u32 = 5;

/// A `429`: the registry wants to be left alone.
#[derive(Debug, thiserror::Error)]
#[error("{0} answered status 429")]
struct Limited(&'static str);

#[derive(Clone, Copy)]
enum Kind {
    Crates,
    Maven,
}

pub struct Conditional {
    kind: Kind,
}

impl Conditional {
    pub const CRATES: Self = Self { kind: Kind::Crates };
    pub const MAVEN: Self = Self { kind: Kind::Maven };
}

/// A `200`'s newest version and etag; `None` when there is nothing new to record.
type Answer = Option<(String, Option<String>)>;

#[async_trait]
impl Feed for Conditional {
    fn name(&self) -> &'static str {
        match self.kind {
            Kind::Crates => "crates",
            Kind::Maven => "maven",
        }
    }

    // ponytail: one request at a time, so a pull covers what `max_seconds` of round trips reach.
    // Ask concurrently if the packages outgrow a day's pulls.
    async fn pull(&self, _cursor: Option<&str>, _etag: Option<&str>, limits: &Limits) -> laravel::Result<Pulled> {
        let started = Instant::now();
        let out_of_time = || started.elapsed().as_secs() >= limits.max_seconds;
        let registry = self.name();
        let stale = laravel::now().minus(FRESH_HOURS.hours()).timestamp();
        // `feed_cursors.feed` holds 255 characters: a longer name has no place to keep its answer.
        let packages = db::query!(
            "SELECT p.name, c.cursor, c.etag
             FROM (SELECT DISTINCT name FROM library_packages
                   WHERE registry = {registry} AND char_length({registry} || ':' || name) <= 255) p
             LEFT JOIN feed_cursors c ON c.feed = {registry} || ':' || p.name
             WHERE c.updated_at IS NULL OR c.updated_at <= {stale}
             ORDER BY c.updated_at ASC NULLS FIRST, p.name"
        )
        .select()
        .await?;

        let total = packages.len();
        let mut releases = Vec::new();
        let mut states = Vec::new();
        let mut answered = false;
        let mut failures = 0;
        let mut failure = None;
        for package in packages {
            // The first package is asked whatever the time, or a pull could end having done nothing.
            if (out_of_time() && !states.is_empty())
                || failures >= GIVE_UP_AFTER
                || releases.len() >= limits.max_events.max(1)
            {
                break;
            }
            let name: String = package.try_get("name")?;
            let mut cursor: Option<String> = package.try_get("cursor")?;
            let mut etag: Option<String> = package.try_get("etag")?;
            let request_limits = Limits {
                max_seconds: limits
                    .max_seconds
                    .saturating_sub(started.elapsed().as_secs())
                    .clamp(1, REQUEST_SECONDS),
                ..*limits
            };
            match self.ask(&name, etag.as_deref(), &request_limits).await {
                Ok(answer) => {
                    answered = true;
                    failures = 0;
                    if let Some((newest, new_etag)) = answer {
                        // A first answer is only where the package stands, as on every feed.
                        if cursor.as_ref().is_some_and(|seen| *seen != newest) {
                            releases.push(Release {
                                registry,
                                name: name.clone(),
                                version: newest.clone(),
                            });
                        }
                        cursor = Some(newest);
                        etag = new_etag;
                    }
                }
                // Its state is left alone, so it is first in line next time.
                Err(error) if error.is::<Limited>() => {
                    failure = Some(error);
                    break;
                }
                // No other answer will come from asking again: to the back of the line.
                Err(error) if error.is::<net::Refused>() => {
                    tracing::warn!(registry, package = name, %error, "a feed has no answer for a package");
                    answered = true;
                    failures = 0;
                }
                Err(error) => {
                    // Cut off by the pull's own end: it is first in line next time.
                    if out_of_time() && !states.is_empty() {
                        break;
                    }
                    tracing::warn!(registry, package = name, %error, "a feed could not ask about a package");
                    failures += 1;
                    failure = Some(error);
                }
            }
            // A failed one goes to the back too, or it would be first in every pull.
            states.push(FeedState {
                feed: format!("{registry}:{name}"),
                cursor,
                etag,
            });
        }
        if let Some(error) = failure
            && !answered
        {
            return Err(error);
        }
        Ok(Pulled {
            releases,
            cursor: String::new(),
            etag: None,
            caught_up: states.len() == total,
            states,
            gap: false,
        })
    }
}

impl Conditional {
    async fn ask(&self, name: &str, etag: Option<&str>, limits: &Limits) -> laravel::Result<Answer> {
        let url = match self.kind {
            Kind::Crates => sparse_index_url(name),
            Kind::Maven => metadata_url(name),
        };
        let Some(url) = url else {
            return Ok(None);
        };
        let mut request = client::get(url);
        if let Some(etag) = etag {
            request = request.header("if-none-match", etag);
        }
        fetch(self.name(), request, &[304, 404, 410, 429], limits, async |response| {
            match response.status().as_u16() {
                200 => {}
                429 => return Err(Limited(self.name()).into()),
                _ => return Ok(None),
            }
            let etag = response.header("etag").map(str::to_owned);
            let body = net::body_within(response, limits.max_bytes).await?;
            let body = String::from_utf8_lossy(&body);
            let newest = match self.kind {
                Kind::Crates => newest_crate(&body),
                Kind::Maven => newest_artifact(&body),
            };
            let newest = newest.ok_or_else(|| net::refused(format!("{} named no version", self.name())))?;
            Ok(Some((newest, etag)))
        })
        .await
    }
}

/// `None` for what cannot be a crate's name.
fn sparse_index_url(name: &str) -> Option<String> {
    let name = name.to_ascii_lowercase();
    if !name.is_ascii() {
        return None;
    }
    let prefix = match name.len() {
        0 => return None,
        1 | 2 => name.len().to_string(),
        3 => format!("3/{}", &name[..1]),
        _ => format!("{}/{}", &name[..2], &name[2..4]),
    };
    Some(format!("https://index.crates.io/{prefix}/{name}"))
}

/// `None` for a name that is not `group:artifact`.
fn metadata_url(name: &str) -> Option<String> {
    let (group, artifact) = name.split_once(':')?;
    Some(format!(
        "https://repo1.maven.org/maven2/{}/{artifact}/maven-metadata.xml",
        group.replace('.', "/")
    ))
}

/// The index has one line per version, in the order they were published.
fn newest_crate(index: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Line {
        vers: String,
        yanked: bool,
    }
    index
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Line>(line).ok())
        .find(|line| !line.yanked)
        .map(|line| line.vers)
}

/// `<latest>`, else the last `<version>`.
fn newest_artifact(metadata: &str) -> Option<String> {
    let (_, rest) = metadata
        .split_once("<latest>")
        .or_else(|| metadata.rsplit_once("<version>"))?;
    let (version, _) = rest.split_once('<')?;
    Some(version.trim().to_owned()).filter(|version| !version.is_empty())
}
