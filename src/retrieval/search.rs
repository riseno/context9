use context9_core::{ContextSnippet, LibraryId};
use laravel::db::{self, Vector};
use laravel::time::Timestamp;
use laravel_ai::{Embedder, Input};

use super::pack;
use crate::models::{Library, LibraryState, LibraryVersion};

pub const DEFAULT_TOKEN_BUDGET: u32 = 5000;
/// Longer queries are cut, which bounds the embedding request and the tsquery (Postgres rejects
/// one over 1 MB).
const MAX_QUERY_CHARS: usize = 1000;

#[derive(Debug, Clone)]
pub struct ContextRequest {
    pub library_id: LibraryId,
    pub query: String,
    pub language: Option<String>,
    /// Wins over a version in `library_id`.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContextAnswer {
    pub snippets: Vec<ContextSnippet>,
    /// Set when the requested version is not indexed and another one was served.
    pub note: Option<String>,
    /// The version the request asked for, if any.
    pub requested: Option<String>,
    /// The label of the version served.
    pub served: String,
    pub indexed_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContextOutcome {
    Found(ContextAnswer),
    NotFound,
}

/// The served generation's snippets that best answer the query, fused from vector and full-text
/// rankings, within `token_budget`. A requested version that is not indexed falls back to the
/// default version with a note; a served version with no snippets is not found.
pub async fn query_context(
    request: &ContextRequest,
    embedder: &Embedder,
    token_budget: u32,
) -> laravel::Result<ContextOutcome> {
    let query: String = request.query.trim().chars().take(MAX_QUERY_CHARS).collect();
    if query.is_empty() {
        return Err(laravel::Error::msg("query must not be empty"));
    }
    let Some((library, moved)) = served_library(&request.library_id.slug()).await? else {
        return Ok(ContextOutcome::NotFound);
    };
    // Generation 0 has never finalized; a failed re-index keeps serving its last generation.
    let versions = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::generation.gt(0))
        .get()
        .await?;
    let requested = [request.version.as_deref(), request.library_id.version.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|version| !version.is_empty());
    let exact = requested.and_then(|requested| versions.iter().find(|version| same_version(&version.label, requested)));
    let Some(served) = exact.or_else(|| versions.iter().find(|version| version.is_default)) else {
        return Ok(ContextOutcome::NotFound);
    };
    let fallback = match (requested, exact) {
        (Some(requested), None) => Some(format!("version {requested} is not indexed; showing {}", served.label)),
        _ => None,
    };
    let note = [moved, fallback]
        .into_iter()
        .flatten()
        .reduce(|moved, fallback| format!("{moved}; {fallback}"));

    let query_vec = Vector::from(
        embedder
            .embed(std::slice::from_ref(&query), Input::Query)
            .await?
            .pop()
            .ok_or_else(|| laravel::Error::msg("the embeddings server returned no vector"))?,
    );
    let (version_id, language) = (served.id, request.language.clone());
    // Reads the served generation in the snippets' snapshot: `served.generation`, read before the
    // embedding call, may have been replaced and deleted by a re-index since.
    // ponytail: exact vector scan of the version (no ANN index), ~250 ms at 100k snippets (docs/spikes/retrieval-latency.md); add HNSW past ~50k.
    let rows = db::query!(
        "WITH vec AS (
             SELECT id, rank() OVER (ORDER BY distance) AS r FROM (
                 SELECT id, embedding <=> {query_vec} AS distance
                 FROM snippets
                 WHERE library_version_id = {version_id} AND embedding IS NOT NULL
                   AND generation = (SELECT generation FROM library_versions WHERE id = {version_id})
                 ORDER BY distance LIMIT 50
             ) nearest
         ), fts AS (
             SELECT id, rank() OVER (ORDER BY score DESC) AS r FROM (
                 SELECT id, ts_rank_cd(tsv, terms) AS score
                 FROM snippets, websearch_to_tsquery('english', {query}) AS terms
                 WHERE library_version_id = {version_id} AND tsv @@ terms
                   AND generation = (SELECT generation FROM library_versions WHERE id = {version_id})
                 ORDER BY score DESC LIMIT 50
             ) matched
         ), fused AS (
             SELECT COALESCE(vec.id, fts.id) AS id,
                    COALESCE(1.0 / (60 + vec.r), 0) + COALESCE(1.0 / (60 + fts.r), 0) AS score
             FROM vec FULL JOIN fts ON fts.id = vec.id
         )
         SELECT s.kind, s.title, s.description, s.language, s.code, s.content, s.source_url, s.token_count,
                d.title AS page_title, d.path AS source_file
         FROM fused JOIN snippets s ON s.id = fused.id JOIN documents d ON d.id = s.document_id
         ORDER BY fused.score + CASE WHEN lower(s.language) = lower({language}::text) THEN 0.02 ELSE 0 END DESC, s.id
         LIMIT 30"
    )
    .select()
    .await?;

    let ranked = rows
        .iter()
        .map(|row| {
            Ok(ContextSnippet {
                kind: row.try_get("kind")?,
                title: row.try_get("title")?,
                description: row.try_get("description")?,
                language: row.try_get("language")?,
                code: row.try_get("code")?,
                content: row.try_get("content")?,
                source_url: row.try_get("source_url")?,
                token_count: row.try_get("token_count")?,
                page_title: row.try_get("page_title")?,
                source_file: row.try_get("source_file")?,
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    if ranked.is_empty() {
        return Ok(ContextOutcome::NotFound);
    }
    Ok(ContextOutcome::Found(ContextAnswer {
        snippets: pack(ranked, token_budget),
        note,
        requested: requested.map(str::to_owned),
        served: served.label.clone(),
        indexed_at: served.indexed_at,
    }))
}

/// The active library for `slug`, or the active library a `Redirect` one moved to, with a note.
/// Only one hop is followed, so a chain or a self-redirect is not found.
async fn served_library(slug: &str) -> laravel::Result<Option<(Library, Option<String>)>> {
    let Some(library) = Library::first_where(Library::slug.eq(slug)).await? else {
        return Ok(None);
    };
    match (library.state, library.redirect_to.as_deref()) {
        (LibraryState::Active, _) => Ok(Some((library, None))),
        (LibraryState::Redirect, Some(target)) if target != slug => {
            let target =
                Library::first_where(Library::slug.eq(target) & Library::state.eq(LibraryState::Active)).await?;
            Ok(target.map(|target| {
                let note = format!("{slug} has moved to {}", target.slug);
                (target, Some(note))
            }))
        }
        _ => Ok(None),
    }
}

/// Labels match ignoring case and a leading `v`: `v1.2` serves a request for `1.2`.
fn same_version(label: &str, requested: &str) -> bool {
    let bare = |version: &str| version.strip_prefix(['v', 'V']).unwrap_or(version).to_lowercase();
    bare(label) == bare(requested)
}
