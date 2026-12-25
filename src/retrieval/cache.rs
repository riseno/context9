//! Answers kept in the framework cache (`CACHE_STORE`) by what they are made from, so a repeated
//! query costs one read of the store and no embedding. A context answer's key holds the served
//! version's ID and generation, so a re-index changes it and nothing is purged; a library that is
//! no longer served (taken down, disallowed) is turned away before its key is made.

use std::sync::atomic::Ordering;
use std::time::Duration;

use laravel::cache;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::search::{ContextRequest, Served};
use crate::config::limits::Limits;
use crate::models::Library;
use crate::observability::metrics::{CACHE_HIT, CACHE_MISS};

/// How long a search answer is kept: a short life in place of invalidating it.
pub const SEARCH_TTL: Duration = Duration::from_secs(60);

/// An answer as it is sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cached {
    pub body: String,
    pub content_type: String,
    /// A strong ETag: the SHA-256 of the body, quoted.
    pub etag: String,
}

impl Cached {
    pub fn text(body: String) -> Self {
        Self::new(body, "text/plain; charset=utf-8")
    }

    pub fn json(body: &impl Serialize) -> laravel::Result<Self> {
        Ok(Self::new(serde_json::to_string(body)?, "application/json"))
    }

    fn new(body: String, content_type: &str) -> Self {
        let etag = format!("\"{}\"", hex::encode(Sha256::digest(&body)));
        Self {
            body,
            content_type: content_type.to_owned(),
            etag,
        }
    }
}

/// `ctx:{slug}:{version_id}:{generation}:{sha256 of what was asked}`: the query lowercased with
/// its whitespace collapsed, the language, the versions asked for (the answer says how it served
/// them), the answer's `kind` and its token budget.
pub fn key(request: &ContextRequest, served: &Served, kind: &str, budget: u32) -> String {
    let query = request
        .query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let versions = (&request.version, &request.library_id.version);
    let asked = json!([query, request.language, versions, kind, budget]).to_string();
    format!(
        "ctx:{}:{}:{}:{}",
        request.library_id.slug(),
        served.version.id,
        served.version.generation,
        hex::encode(Sha256::digest(asked))
    )
}

/// `search:{sha256 of the name and query}:{resolve epoch}`, the epoch being when a library last
/// changed, so a takedown, a new library or a move is a new key.
pub async fn search_key(library_name: &str, query: &str) -> laravel::Result<String> {
    let epoch: Option<Timestamp> = Library::query().max(Library::updated_at).await?;
    let asked = json!([library_name, query]).to_string();
    Ok(format!(
        "search:{}:{}",
        hex::encode(Sha256::digest(asked)),
        epoch.map_or(0, |at| at.as_microsecond())
    ))
}

/// How long a context answer is kept, `CACHE_RESPONSE_SECONDS`.
pub fn context_ttl() -> Duration {
    Duration::from_secs(Limits::current().cache_response_seconds)
}

/// The answer kept under `key`, counted as a hit or a miss. A value of another shape, kept before
/// a deploy changed [`Cached`], is a miss.
pub async fn lookup(key: &str) -> laravel::Result<Option<Cached>> {
    let kept: Option<Value> = cache::get(&slot(key)).await?;
    let hit = kept
        .and_then(|value| serde_json::from_value::<(String, Cached)>(value).ok())
        .and_then(|(kept, cached)| (kept == key).then_some(cached));
    let counter = if hit.is_some() { &CACHE_HIT } else { &CACHE_MISS };
    counter.fetch_add(1, Ordering::Relaxed);
    Ok(hit)
}

/// Keeps `cached` under `key` for `ttl`. A failed write is reported, and the answer still goes out.
pub async fn store(key: &str, cached: &Cached, ttl: Duration) {
    if let Err(error) = cache::put(&slot(key), (key, cached), ttl).await {
        laravel::report(error);
    }
}

/// Where `key` is kept: one of `CACHE_RESPONSE_MAX_ENTRIES` slots, so no store holds more answers
/// than that, at no cost per request. Expired ones are pruned by the store.
// ponytail: direct-mapped, so two answers whose keys share a slot replace each other, and 5,000
// distinct answers fill about 63% of the slots; two-way slots or an LRU table if the hit rate shows it.
fn slot(key: &str) -> String {
    let digest = Sha256::digest(key);
    let hash = u64::from_be_bytes(digest[..8].try_into().expect("a SHA-256 has 8 bytes"));
    format!(
        "response:{}",
        hash % Limits::current().cache_response_max_entries.max(1)
    )
}
