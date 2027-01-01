use std::time::Instant;

use context9_core::version::{self, Candidate, MAX_REQUEST_CHARS, Resolution};
use context9_core::{ContextSnippet, LibraryId, format_context};
use context9_parser::count_tokens;
use laravel::db::{self, DatabaseError, Row, Vector};
use laravel::time::Timestamp;

use super::cache::{self, Cached, Kind};
use super::pack;
use super::rank::{self, Ranked};
use super::shed::{self, Mode, Shedding};
use crate::ai;
use crate::app::statement_cancelled;
use crate::config::embeddings::Embeddings;
use crate::config::retrieval::Retrieval;
use crate::models::{Library, LibraryState, LibraryVersion};
use crate::observability::metrics::{Phase, Phases};
use crate::ondemand::{self, Lookup};

pub const DEFAULT_TOKEN_BUDGET: u32 = 5000;
pub const MIN_TOKEN_BUDGET: u32 = 1000;
pub const MAX_TOKEN_BUDGET: u32 = 20_000;
/// Longer queries are cut, which bounds the embedding request and the tsquery (Postgres rejects
/// one over 1 MB).
const MAX_QUERY_CHARS: usize = 1000;
/// The best-ranked snippets an answer is packed from.
const PACKED_FROM: usize = 30;
/// Said by an answer made after its ranking query was cancelled ([`Degraded::Timeout`]).
const TIMEOUT_NOTE: &str = "the library is busy; ranked by full text alone";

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
    /// Says which version was served when it is not the one requested, and that a library moved.
    pub note: Option<String>,
    /// The version the request asked for, if any, without control characters and cut to 100.
    pub requested: Option<String>,
    /// The label of the version served.
    pub served: String,
    pub status: VersionStatus,
    pub indexed_at: Option<Timestamp>,
    /// Why it was ranked by full text alone where its vectors could have ranked it, or where the
    /// full ranking ran out of time: a later call may rank better.
    pub degraded: Option<Degraded>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Degraded {
    /// The query embedding failed.
    Failed,
    /// The query was not embedded, as queries are shed (`shed::mode`).
    Shed,
    /// The ranking query was cancelled by the statement timeout.
    Timeout,
}

/// How the served version relates to the requested one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionStatus {
    /// The requested version, or the default when none was requested.
    Verified,
    /// The version a range or a version close to the request picked.
    Resolved,
    /// The default, as nothing indexed matches the request.
    Fallback,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContextOutcome {
    Found(ContextAnswer),
    NotFound,
    /// The library is served, but its query had no vector (shed, or the embedding failed) and full
    /// text alone found nothing: that says nothing of its documentation, so a later call may find
    /// some.
    Busy,
}

/// What a query of a library answers: its answer as sent, or why there is none (yet).
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// `degraded` for an answer made by full text alone, which no client may keep.
    Context {
        answer: Cached,
        degraded: bool,
    },
    Unavailable(Lookup),
    /// [`ContextOutcome::Busy`]: not an answer to keep, nor a library without documentation.
    Busy,
}

/// [`query_context`] as `kind`, from the response cache when the served version answered the same
/// before (nothing is embedded), else kept there; either way one of the library's queries. A
/// degraded answer marks the request (`shed::mark_lexical`), but for a timed out one; a shed one is
/// kept a minute under its own key, which only a lexical query reads. For a library nothing is served of, or no snippet of
/// answers, an on-demand lookup of its ID, which is never kept. The time of each phase run is added
/// to `phases` and observed.
pub async fn query_or_request(
    request: &ContextRequest,
    kind: Kind,
    token_budget: u32,
    phases: &mut Phases,
) -> laravel::Result<Answer> {
    let answer = answer_or_request(request, kind, token_budget, phases).await;
    phases.observe();
    answer
}

async fn answer_or_request(
    request: &ContextRequest,
    kind: Kind,
    token_budget: u32,
    phases: &mut Phases,
) -> laravel::Result<Answer> {
    if let Some(served) = phases.time(Phase::Cache, served_version(request)).await? {
        let key = cache::key(request, &served, kind, token_budget);
        if let Some(kept) = phases.time(Phase::Cache, kept(&key, served.library_id)).await? {
            return Ok(kept);
        }
        let degraded_key = cache::degraded(&key);
        let tuning = Retrieval::current();
        let found = match query_served(served, request, token_budget, &tuning, phases).await? {
            ContextOutcome::Busy => return Ok(Answer::Busy),
            ContextOutcome::Found(found) => Some(found),
            ContextOutcome::NotFound => None,
        };
        if let Some(found) = found {
            let started = Instant::now();
            let answer = cache::render(kind, request, &found)?;
            phases.add(Phase::Rank, started);
            let Some(why) = found.degraded else {
                phases
                    .time(Phase::Cache, cache::store(&key, &answer, cache::context_ttl()))
                    .await;
                return Ok(Answer::Context {
                    answer,
                    degraded: false,
                });
            };
            // Only a lexical query reads it, and a failed embedding is no reason to be one.
            let ttl = cache::degraded_ttl();
            if why == Degraded::Shed && !ttl.is_zero() {
                phases
                    .time(Phase::Cache, cache::store(&degraded_key, &answer, ttl))
                    .await;
            }
            // Not the embedder's doing, so the request is not marked lexical.
            return Ok(match why {
                Degraded::Timeout => Answer::Context { answer, degraded: true },
                Degraded::Shed | Degraded::Failed => degraded(answer),
            });
        }
    }
    Ok(Answer::Unavailable(ondemand::request_by_id(&request.library_id).await?))
}

/// The answer kept under `key`, or while queries are shed the degraded one, counted as a query.
async fn kept(key: &str, library_id: u64) -> laravel::Result<Option<Answer>> {
    let kept = match cache::lookup(key).await? {
        Some(answer) => Some(Answer::Context {
            answer,
            degraded: false,
        }),
        None if shed::mode().await? == Mode::Lexical => cache::lookup(&cache::degraded(key)).await?.map(degraded),
        None => None,
    };
    if kept.is_some() {
        count_query(library_id).await;
    }
    Ok(kept)
}

fn degraded(answer: Cached) -> Answer {
    shed::mark_lexical();
    Answer::Context { answer, degraded: true }
}

/// The budget of an answer to a caller who asked for `requested` tokens.
pub fn clamp_budget(requested: Option<i64>) -> u32 {
    requested.map_or(DEFAULT_TOKEN_BUDGET, |tokens| {
        let clamped = tokens.clamp(MIN_TOKEN_BUDGET.into(), MAX_TOKEN_BUDGET.into());
        u32::try_from(clamped).expect("within the bounds, which are u32s")
    })
}

/// The served generation's snippets that best answer the query, from the version
/// [`served_version`] picks: see [`query_served`].
pub async fn query_context(request: &ContextRequest, token_budget: u32) -> laravel::Result<ContextOutcome> {
    query_context_tuned(request, token_budget, &Retrieval::current()).await
}

/// [`query_context`] ranked by `tuning`.
pub async fn query_context_tuned(
    request: &ContextRequest,
    token_budget: u32,
    tuning: &Retrieval,
) -> laravel::Result<ContextOutcome> {
    match served_version(request).await? {
        Some(served) => query_served(served, request, token_budget, tuning, &mut Phases::start()).await,
        None => Ok(ContextOutcome::NotFound),
    }
}

/// The version a query is answered from, picked before anything is embedded, so a cached answer
/// is found by its ID and generation (`retrieval::cache`).
#[derive(Debug)]
pub(super) struct Served {
    pub version: LibraryVersion,
    /// The version the request asked for, as the answer repeats it.
    requested: Option<String>,
    library_id: u64,
    note: Option<String>,
    status: VersionStatus,
}

/// The version of the library `request` names that answers it, if the library is served: the
/// requested version resolved among the finalized ones (see [`version::resolve`]), with a note
/// naming the version served unless it matched exactly; the newest one answers while the default
/// has never finalized.
async fn served_version(request: &ContextRequest) -> laravel::Result<Option<Served>> {
    let Some((library, moved)) = served_library(&request.library_id.slug()).await? else {
        return Ok(None);
    };
    // Generation 0 has never finalized; a failed re-index keeps serving its last generation.
    let mut versions = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::generation.gt(0))
        .order_by(LibraryVersion::id)
        .get()
        .await?;
    let requested = [request.version.as_deref(), request.library_id.version.as_deref()]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|version| !version.is_empty());
    let candidates: Vec<Candidate> = versions
        .iter()
        .map(|version| Candidate {
            label: &version.label,
            is_default: version.is_default,
        })
        .collect();
    let resolution = match requested {
        Some(requested) => version::resolve(requested, &candidates),
        None => candidates
            .iter()
            .position(|candidate| candidate.is_default)
            .map(Resolution::Exact),
    }
    // Until the default version is served, the newest one answers.
    .or_else(|| version::newest(&candidates).map(Resolution::Fallback));
    let Some(resolution) = resolution else {
        return Ok(None);
    };
    let shown = requested.map(shown);
    let (index, status) = match resolution {
        Resolution::Exact(index) => (index, VersionStatus::Verified),
        Resolution::Resolved(index) => (index, VersionStatus::Resolved),
        Resolution::Fallback(index) => (index, VersionStatus::Fallback),
    };
    let served = versions.swap_remove(index);
    let version_note = match (&shown, status) {
        (Some(requested), VersionStatus::Resolved) => Some(format!("version {requested} resolved to {}", served.label)),
        (Some(requested), VersionStatus::Fallback) => {
            Some(format!("version {requested} is not indexed; showing {}", served.label))
        }
        (None, VersionStatus::Fallback) => Some(format!("latest is not indexed; showing {}", served.label)),
        _ => None,
    };
    let note = [moved, version_note]
        .into_iter()
        .flatten()
        .reduce(|moved, version| format!("{moved}; {version}"));
    Ok(Some(Served {
        version: served,
        requested: shown,
        library_id: library.id,
        note,
        status,
    }))
}

/// The snippets of `served`'s generation that best answer the query, fused from vector and
/// full-text rankings (full text alone without a query vector, or for a version embedded in
/// another space), within `token_budget` rendered tokens. A served version with no snippets is not found.
/// A ranking cancelled by the statement timeout is run once more, by full text alone over a quarter
/// of the candidates within 3 s.
/// A query left without a vector, with nothing found, is [`ContextOutcome::Busy`], never an error.
async fn query_served(
    Served {
        version: served,
        requested,
        library_id,
        note,
        status,
    }: Served,
    request: &ContextRequest,
    token_budget: u32,
    tuning: &Retrieval,
    phases: &mut Phases,
) -> laravel::Result<ContextOutcome> {
    let query: String = request.query.trim().chars().take(MAX_QUERY_CHARS).collect();
    if query.is_empty() {
        return Err(laravel::Error::msg("query must not be empty"));
    }

    // Vectors of another space than the query's can't be compared, so a version not re-embedded
    // since the embedding config changed answers from full text, as it does when an embeddings
    // server busy with indexing (or down) gives no query vector, and while queries are shed.
    let space = Embeddings::current().space();
    let embedded = match served.embedding_space.as_deref() == Some(space.as_str()) {
        true => Some(phases.time(Phase::Embed, ai::embed_query(&query)).await),
        false => None,
    };
    if let Some(Err(error)) = &embedded
        && !error.is::<Shedding>()
    {
        ai::warn_failed(error, "ranking by full text alone");
    }
    let unembedded = matches!(embedded, Some(Err(_)));
    let query_vec = embedded.as_ref().and_then(|embedded| embedded.as_ref().ok()).cloned();
    let (version_id, candidates) = (served.id, tuning.candidates);
    let mut timed_out = false;
    let ranked_rows = async {
        match ranking(version_id, &space, query_vec, &query, candidates).await {
            Err(error) if error.downcast_ref::<DatabaseError>().is_some_and(statement_cancelled) => {
                tracing::warn!("the ranking query was cancelled; ranking by full text alone");
                timed_out = true;
                let retried = db::transaction(async |_| {
                    db::query!("SET LOCAL statement_timeout = '3s'").statement().await?;
                    ranking(version_id, &space, None, &query, (candidates / 4).max(1)).await
                })
                .await;
                // Finding nothing this way says nothing about the library. Without a query
                // vector, that and a retry cancelled too are busy, below.
                match retried {
                    Err(again)
                        if unembedded && again.downcast_ref::<DatabaseError>().is_some_and(statement_cancelled) =>
                    {
                        Ok(Vec::new())
                    }
                    Ok(rows) if rows.is_empty() && !unembedded => Err(error),
                    retried => retried,
                }
            }
            rows => rows,
        }
    };
    let rows = phases.time(Phase::Sql, ranked_rows).await?;

    let started = Instant::now();
    let found = rows
        .iter()
        .map(|row| {
            let snippet = ContextSnippet {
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
            };
            let score = rank::fuse(row.try_get("vector_rank")?, row.try_get("fts_rank")?, tuning);
            Ok(Ranked {
                snippet,
                document_id: row.try_get("document_id")?,
                score,
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    if found.is_empty() {
        return match embedded {
            Some(Err(_)) => {
                shed::mark_lexical();
                Ok(ContextOutcome::Busy)
            }
            _ => Ok(ContextOutcome::NotFound),
        };
    }
    let ordered = rank::order(found, &query, request.language.as_deref(), tuning);
    let ranked = rank::collapse_sections(ordered, tuning.per_section)
        .into_iter()
        .take(PACKED_FROM)
        .map(|ranked| ranked.snippet)
        .collect();
    phases.add(Phase::Rank, started);
    phases.time(Phase::Cache, count_query(library_id)).await;
    let started = Instant::now();
    let note = match timed_out {
        true => Some(note.map_or_else(|| TIMEOUT_NOTE.to_owned(), |note| format!("{note}; {TIMEOUT_NOTE}"))),
        false => note,
    };
    let note_tokens = count_tokens(&format_context(&[], note.as_deref()));
    let snippets = pack(ranked, token_budget.saturating_sub(note_tokens));
    phases.add(Phase::Rank, started);
    Ok(ContextOutcome::Found(ContextAnswer {
        snippets,
        note,
        requested,
        served: served.label,
        status,
        indexed_at: served.indexed_at,
        degraded: match &embedded {
            _ if timed_out => Some(Degraded::Timeout),
            Some(Err(error)) if error.is::<Shedding>() => Some(Degraded::Shed),
            Some(Err(_)) => Some(Degraded::Failed),
            _ => None,
        },
    }))
}

/// The ids both rankings find in `version_id`'s served generation, with their places and their
/// snippets; full text alone without a `query_vec`.
async fn ranking(
    version_id: u64,
    space: &str,
    query_vec: Option<Vector>,
    query: &str,
    candidates: i64,
) -> laravel::Result<Vec<Row>> {
    let fallback = query_vec.is_none();
    // Reads the served generation and its space in the snippets' snapshot: `served`, read before
    // the embedding call, may have been replaced and deleted by a re-index since. A vector of
    // another length than the query's (in a generation mixed before reuse checked lengths) is
    // left out of the vector ranking, as pgvector refuses to compare the two. It is told by its
    // stored size (4 bytes a dimension and a header of at most 8; a vector column is never
    // compressed), as `vector_dims` would read every vector from TOAST a second time, a third of
    // the ranking's time. Full text alone,
    // the fallback, matches any word of the question, as hardly one snippet holds all of them;
    // beside the vector ranking it needs them all, which ranks better there.
    // ponytail: exact vector scan of the version (no ANN index): 74 ms for django's 10k snippets, p95 0.25 s at 100k and 1.6 s at 300k; an HNSW expression index passed the eval gate: adopt it when one version passes 100k snippets.
    db::query!(
        "WITH vec AS (
             SELECT id, rank() OVER (ORDER BY distance) AS r FROM (
                 SELECT id, embedding <=> {query_vec} AS distance
                 FROM snippets
                 WHERE library_version_id = {version_id} AND embedding IS NOT NULL AND {query_vec}::vector IS NOT NULL
                   AND pg_column_size(embedding) BETWEEN 4 * vector_dims({query_vec}::vector) + 4
                                                     AND 4 * vector_dims({query_vec}::vector) + 8
                   AND generation = (SELECT generation FROM library_versions
                                     WHERE id = {version_id} AND embedding_space = {space})
                 ORDER BY distance LIMIT {candidates}
             ) nearest
         ), fts AS (
             SELECT id, rank() OVER (ORDER BY score DESC) AS r FROM (
                 SELECT id, ts_rank_cd(tsv, terms) AS score
                 FROM snippets, CAST(CASE WHEN {fallback}
                     THEN replace(plainto_tsquery('english', {query})::text, ' & ', ' | ')
                     ELSE websearch_to_tsquery('english', {query})::text END AS tsquery) AS terms
                 WHERE library_version_id = {version_id} AND tsv @@ terms
                   AND generation = (SELECT generation FROM library_versions WHERE id = {version_id})
                 ORDER BY score DESC LIMIT {candidates}
             ) matched
         )
         SELECT vec.r AS vector_rank, fts.r AS fts_rank, s.document_id,
                s.kind, s.title, s.description, s.language, s.code, s.content, s.source_url, s.token_count,
                d.title AS page_title, d.path AS source_file
         FROM vec FULL JOIN fts ON fts.id = vec.id
         JOIN snippets s ON s.id = COALESCE(vec.id, fts.id) JOIN documents d ON d.id = s.document_id
         ORDER BY s.id"
    )
    .select()
    .await
}

/// Adds one to today's served queries of the library, for refresh tiers; a failure is reported.
async fn count_query(library_id: u64) {
    let day = laravel::time::today();
    let counted = db::query!(
        "INSERT INTO query_stats (library_id, day, queries) VALUES ({library_id}, {day}, 1)
         ON CONFLICT (library_id, day) DO UPDATE SET queries = query_stats.queries + 1"
    )
    .insert()
    .await;
    if let Err(error) = counted {
        laravel::report(error);
    }
}

/// The active library for `slug`, or the active library a `Redirect` one moved to, with a note.
/// Only one hop is followed, so a chain or a self-redirect is not found.
pub async fn served_library(slug: &str) -> laravel::Result<Option<(Library, Option<String>)>> {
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

/// A requested version fit to repeat in an answer: no control characters, at most 100 long.
fn shown(requested: &str) -> String {
    requested
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REQUEST_CHARS)
        .collect()
}
