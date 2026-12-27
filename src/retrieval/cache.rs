//! Answers kept in the framework cache (`CACHE_STORE`) by what they are made from, so a repeated
//! query costs one read of the store and no embedding. A context answer's key holds the served
//! version's ID and generation, so a re-index changes it and nothing is purged; a library that is
//! no longer served (taken down, disallowed) is turned away before its key is made.

use std::sync::atomic::Ordering;
use std::time::Duration;

use context9_core::format_context;
use laravel::cache;
use laravel::time::{Dates, Timestamp};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::search::{ContextAnswer, ContextRequest, Served, VersionStatus};
use crate::config::limits::Limits;
use crate::models::Library;
use crate::observability;
use crate::observability::metrics::{CACHE_HIT, CACHE_MISS};

/// How long a search answer is kept: a short life in place of invalidating it.
pub const SEARCH_TTL: Duration = Duration::from_secs(60);
/// How long an answer made by full text alone is kept, for the next caller while queries are shed.
const DEGRADED_TTL: Duration = Duration::from_secs(60);
const DEGRADED: &str = "degraded:";

/// What a context answer is sent as: the text, which `/v2/context` sends by default and
/// `query-docs` sends too, so they share entries; or upstream's JSON (`type=json`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Json,
}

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

/// `ctx:{slug}:{version_id}:{generation}:{sha256 of the rest}`: when the version was indexed (a
/// library withdrawn and allowed again serves generation 1 again), how many snippets it holds (a
/// prune removes some without a new generation), the query lowercased with its
/// whitespace collapsed, the language, the versions asked for (the answer says how it served
/// them), the answer's `kind` and its token budget.
pub(super) fn key(request: &ContextRequest, served: &Served, kind: Kind, budget: u32) -> String {
    let query = request
        .query
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let indexed = served.version.indexed_at.map(|at| at.as_microsecond());
    let versions = (&request.version, &request.library_id.version);
    let kind = match kind {
        Kind::Text => "txt",
        Kind::Json => "json",
    };
    let asked = json!([
        indexed,
        served.version.total_snippets,
        query,
        request.language,
        versions,
        kind,
        budget
    ])
    .to_string();
    format!(
        "ctx:{}:{}:{}:{}",
        request.library_id.slug(),
        served.version.id,
        served.version.generation,
        hex::encode(Sha256::digest(asked))
    )
}

/// Where an answer to the request of `key` made by full text alone is kept, apart from the answer
/// made with its vector, which it must never stand in for.
pub(super) fn degraded(key: &str) -> String {
    format!("{DEGRADED}{key}")
}

/// `answer` as `kind`.
pub(super) fn render(kind: Kind, request: &ContextRequest, answer: &ContextAnswer) -> laravel::Result<Cached> {
    match kind {
        Kind::Text => Ok(Cached::text(format_context(&answer.snippets, answer.note.as_deref()))),
        Kind::Json => Cached::json(&context_json(&request.library_id.slug(), answer)),
    }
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
pub(super) fn context_ttl() -> Duration {
    Duration::from_secs(Limits::current().cache_response_seconds)
}

/// How long a degraded answer is kept: a minute, and no longer than a context answer.
pub(super) fn degraded_ttl() -> Duration {
    DEGRADED_TTL.min(context_ttl())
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
    observability::note_cache(hit.is_some());
    Ok(hit)
}

/// Keeps `cached` under `key` for `ttl`. A failed write is reported, and the answer still goes out.
pub async fn store(key: &str, cached: &Cached, ttl: Duration) {
    if let Err(error) = cache::put(&slot(key), (key, cached), ttl).await {
        laravel::report(error);
    }
}

/// Where `key` is kept: one of `CACHE_RESPONSE_MAX_ENTRIES` slots, so no store holds more answers
/// than that, at no cost per request. Expired ones are pruned by the store. Degraded answers have
/// slots of their own, so a shed never pushes out the answers kept to be served through it.
// ponytail: direct-mapped, so two answers whose keys share a slot replace each other, and 5,000
// distinct answers fill about 63% of the slots; two-way slots or an LRU table if the hit rate shows it.
fn slot(key: &str) -> String {
    let digest = Sha256::digest(key);
    let hash = u64::from_be_bytes(digest[..8].try_into().expect("a SHA-256 has 8 bytes"));
    let table = if key.starts_with(DEGRADED) {
        "degraded"
    } else {
        "response"
    };
    format!("{table}:{}", hash % Limits::current().cache_response_max_entries.max(1))
}

/// Upstream's JSON shape: code and info snippets in separate lists, `rank` across both.
fn context_json(slug: &str, answer: &ContextAnswer) -> Value {
    let generation_date = answer
        .indexed_at
        .map(|at| at.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .unwrap_or_default();
    let (mut code_snippets, mut info_snippets) = (Vec::new(), Vec::new());
    for (index, snippet) in answer.snippets.iter().enumerate() {
        let rank = index + 1;
        let language = snippet.language.as_deref().unwrap_or_default();
        match &snippet.code {
            Some(code) => code_snippets.push(json!({
                "codeTitle": snippet.title,
                "codeDescription": snippet.description,
                "codeLanguage": language,
                "codeTokens": snippet.token_count,
                "codeId": snippet.source_url,
                "pageTitle": snippet.page_title.as_deref().unwrap_or_default(),
                "codeList": [{ "language": language, "code": code }],
                "generationDate": generation_date,
                "isDynamic": false,
                "sourceFile": snippet.source_file,
                "rank": rank,
            })),
            None => info_snippets.push(json!({
                "pageId": snippet.source_url,
                "breadcrumb": snippet.title,
                "content": snippet.content,
                "contentTokens": snippet.token_count,
                "rank": rank,
            })),
        }
    }
    let mut body = json!({ "libraryId": slug, "codeSnippets": code_snippets, "infoSnippets": info_snippets });
    if let Some(requested) = &answer.requested {
        let status = match answer.status {
            VersionStatus::Verified => "verified",
            VersionStatus::Resolved => "resolved",
            VersionStatus::Fallback => "fallback",
        };
        body["version"] =
            json!({ "libraryId": slug, "requested": requested, "served": answer.served, "status": status });
    }
    body
}
