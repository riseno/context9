//! Embeddings through the framework's AI providers. What stays ours: the task prefixes (the
//! framework's document and query hints only reach Gemini and Nova), the dimension check, the wall
//! time of every call, the day's token budget for queries, and a short cache of query vectors. The
//! framework client does not retry:
//! indexing relies on the workflow step's retries, a query embedding is asked once more after a
//! short first attempt, and one that still fails leaves the query to full text.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use laravel::ai::ProviderError;
use laravel::cache;
use laravel::config::Env;
use laravel::config::ai::{Ai, OpenAiCompatible};
use laravel::container::singleton;
use laravel::db::Vector;
use laravel::http::client::PendingRequest;
use laravel::http::client::reqwest::Url;
use laravel::time::{SignedDuration, Timestamp, ToSpan};
use sha2::{Digest, Sha256};

use crate::config::embeddings::Embeddings;
use crate::config::limits::Limits;
use crate::observability::metrics::{DOCUMENT_EMBEDS, QUERY_EMBEDS};
use crate::retrieval::shed::{self, Mode, Shedding};

pub const EMBEDDINGS_PROVIDER: &str = "embeddings";
const QUERY_EMBEDDINGS_PROVIDER: &str = "query-embeddings";

/// What a text is, for models that embed documents and queries differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Document,
    Query,
}

/// Adds the embeddings server as the provider `embeddings` and makes it the default for
/// embeddings, and the query server as `query-embeddings` when it is set. Requests leave
/// `dimensions` out unless `EMBEDDINGS_REQUEST_DIMENSIONS` is set.
pub fn register(ai: &mut Ai, env: &Env) {
    let config = Embeddings::from_env(env);
    let provider = |url: String| {
        let provider = OpenAiCompatible::new(url)
            .api_key(config.api_key.clone())
            .embedding_model(config.model.clone());
        match config.request_dimensions {
            0 => provider,
            dimensions => provider.embedding_dimensions(dimensions),
        }
    };
    if !config.query_url.is_empty() {
        ai.add_provider(QUERY_EMBEDDINGS_PROVIDER, provider(config.query_url.clone()));
    }
    ai.add_provider(EMBEDDINGS_PROVIDER, provider(config.url.clone()));
    ai.default_embeddings = EMBEDDINGS_PROVIDER.to_owned();
}

/// Lifts the HTTP client's limit per request (30 seconds by default) off requests to the
/// embeddings and query embeddings servers, so only their own timeouts bound them. The framework
/// bounds an AI call with a total timeout only, and a CPU server can take longer than 30 seconds
/// for one batch.
pub fn lift_request_timeout(request: PendingRequest) -> PendingRequest {
    let Ok(url) = request.url() else {
        return request;
    };
    // Parsed like the request's URL, so `LOCALHOST` or an explicit default port still matches.
    let embeddings = Embeddings::current();
    let ours = [embeddings.url, embeddings.query_url]
        .iter()
        .filter_map(|base| Url::parse(base).ok())
        .any(|base| {
            url.as_str()
                .starts_with(&format!("{}/", base.as_str().trim_end_matches('/')))
        });
    match ours {
        true => request.timeout(0.seconds()),
        false => request,
    }
}

/// One vector per text, in order, requested `EMBEDDINGS_BATCH_SIZE` texts at a time. Prefixes
/// each text by `input`; errors when a vector is not `EMBEDDINGS_DIMENSIONS` long. Every call's
/// wall time and failure is counted in `observability::metrics`, by `input`, and a query's wall
/// time also in the shed's p95 and its tokens against the day's budget.
pub async fn embed(texts: &[String], input: Input) -> laravel::Result<Vec<Vector>> {
    let started = Instant::now();
    let sent = send(texts, input).await;
    let elapsed = started.elapsed();
    match input {
        Input::Document => DOCUMENT_EMBEDS.record(elapsed, sent.is_err()),
        Input::Query => {
            QUERY_EMBEDS.record(elapsed, sent.is_err());
            shed::record_embed(elapsed).await?;
            charge_query(texts, sent.as_ref().map_or(0, |(_, tokens)| *tokens)).await?;
        }
    }
    sent.map(|(vectors, _)| vectors)
}

/// The tokens query embeddings have spent today, in the cache every server shares.
pub async fn query_tokens_today() -> laravel::Result<u64> {
    Ok(cache::get(&spent_key()).await?.unwrap_or(0))
}

fn spent_key() -> String {
    format!("embed:query_tokens:{}", laravel::time::today())
}

/// Adds what a query embedding cost to the day's count: what the provider reports, else (none
/// reported, or a failed call that may still be billed) a token for every 3 bytes sent.
async fn charge_query(texts: &[String], reported: u64) -> laravel::Result<()> {
    let tokens = match reported {
        0 => texts.iter().map(|text| text.len().div_ceil(3) as u64).sum(),
        tokens => tokens,
    };
    let tokens = i64::try_from(tokens).unwrap_or(i64::MAX);
    cache::increment_or_add(&spent_key(), tokens, 2.days()).await?;
    Ok(())
}

async fn budget_spent() -> laravel::Result<bool> {
    let budget = Limits::current().query_embed_tokens_per_day;
    Ok(budget > 0 && query_tokens_today().await? >= budget)
}

async fn send(texts: &[String], input: Input) -> laravel::Result<(Vec<Vector>, u64)> {
    let config = Embeddings::current();
    if input == Input::Document {
        return send_within(texts, input, Duration::from_secs(config.timeout_seconds)).await;
    }
    // An agent is waiting on the answer: a short first attempt, then one retry, together within
    // the query timeout.
    let started = Instant::now();
    let total = Duration::from_secs(config.query_timeout_seconds);
    let first = Duration::from_millis(config.query_first_timeout_ms).min(total);
    let error = match send_within(texts, input, first).await {
        Ok(sent) => return Ok(sent),
        Err(error) => error,
    };
    let left = total.saturating_sub(started.elapsed());
    let retry = Duration::from_millis(config.query_retry_timeout_ms).min(left);
    if retry.is_zero() {
        return Err(error);
    }
    tracing::debug!(kind = error.type_name(), "the query embedding failed; asking once more");
    send_within(texts, input, retry).await
}

async fn send_within(texts: &[String], input: Input, timeout: Duration) -> laravel::Result<(Vec<Vector>, u64)> {
    let config = Embeddings::current();
    let prefix = match input {
        Input::Document => &config.document_prefix,
        Input::Query => &config.query_prefix,
    };
    let provider = match input {
        Input::Query if !config.query_url.is_empty() => QUERY_EMBEDDINGS_PROVIDER,
        _ => EMBEDDINGS_PROVIDER,
    };
    // The framework's embedding cache stays off: it is keyed by input text and expires.
    let response = laravel::ai::embeddings(texts.iter().map(|text| format!("{prefix}{text}")))
        .provider(provider)
        .model(&config.model)
        .batch(config.batch_size.max(1))
        .timeout(i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX).milliseconds())
        .without_cache()
        .await?;
    tracing::debug!(
        texts = texts.len(),
        input_tokens = response.usage.input_tokens,
        "embedded"
    );
    let tokens = response.usage.input_tokens;
    let vectors = response
        .embeddings
        .into_iter()
        .map(|embedding| match embedding.dimensions() {
            dimensions if dimensions == config.dimensions => Ok(Vector::from(embedding.into_vec())),
            dimensions => Err(laravel::Error::msg(format!(
                "expected {}-dimensional embeddings from {}, got {dimensions}",
                config.dimensions, config.model
            ))),
        })
        .collect::<laravel::Result<_>>()?;
    Ok((vectors, tokens))
}

/// The query's vector, the one embedded for the same query in the last
/// `EMBEDDINGS_QUERY_CACHE_SECONDS` if any: agents ask the same question again, and a hosted
/// embedding costs a network round trip. A new one needs one of the shed's permits for the call,
/// and none is asked for while queries are shed or past `QUERY_EMBED_TOKENS_PER_DAY`: the error is
/// then [`shed::Shedding`]. Either way
/// the query is counted (`shed::count_query`).
pub async fn embed_query(query: &str) -> laravel::Result<Vector> {
    let vector = query_vector(query).await;
    shed::count_query(vector.is_ok()).await?;
    vector
}

async fn query_vector(query: &str) -> laravel::Result<Vector> {
    let config = Embeddings::current();
    let (key, ttl) = (
        query_key(&config, query),
        SignedDuration::from_secs(i64::try_from(config.query_cache_seconds).unwrap_or(i64::MAX)),
    );
    let cache = laravel::resolve::<QueryVectors>().await?;
    if let Some(vector) = cache.get(&key, ttl) {
        return Ok(vector);
    }
    if shed::mode().await? == Mode::Lexical || budget_spent().await? {
        return Err(Shedding.into());
    }
    let permit = shed::embed_permit().await?.ok_or(Shedding)?;
    let embedded = embed(&[query.to_owned()], Input::Query).await;
    drop(permit);
    let vector = embedded?
        .pop()
        .ok_or_else(|| laravel::Error::msg("the embeddings server returned no vector"))?;
    cache.put(key, vector.clone(), ttl, config.query_cache_entries);
    Ok(vector)
}

/// Warns that a query embedding failed, by the error's type and the provider's HTTP status: never
/// its message, which a provider may fill with the text it was sent.
pub fn warn_failed(error: &laravel::Error, then: &str) {
    let status = error.downcast_ref::<ProviderError>().and_then(|error| error.status);
    tracing::warn!(kind = error.type_name(), status, "the query embedding failed; {then}");
}

/// `sha256(space \0 query_prefix \0 query)`: a vector of another model, size or prefix never answers.
pub fn query_key(config: &Embeddings, query: &str) -> String {
    let input = format!("{}\0{}\0{query}", config.space(), config.query_prefix);
    hex::encode(Sha256::digest(input.as_bytes()))
}

/// Recent query vectors by [`query_key`], each with when it was embedded on the app's clock;
/// only successful embeddings are kept.
// ponytail: one lock over a map that a full cache scans for its oldest entry; fine at the default
// 2048 entries (8 MB of 1024-dimension vectors), an LRU if it grows by orders of magnitude.
#[singleton]
#[derive(Default)]
pub struct QueryVectors(Mutex<HashMap<String, (Timestamp, Vector)>>);

impl QueryVectors {
    fn get(&self, key: &str, ttl: SignedDuration) -> Option<Vector> {
        let vectors = self.0.lock().expect("the query vector cache");
        vectors
            .get(key)
            .filter(|(embedded_at, _)| age(*embedded_at) < ttl)
            .map(|(_, vector)| vector.clone())
    }

    fn put(&self, key: String, vector: Vector, ttl: SignedDuration, entries: usize) {
        if entries == 0 || ttl.is_zero() {
            return;
        }
        let mut vectors = self.0.lock().expect("the query vector cache");
        vectors.retain(|_, (embedded_at, _)| age(*embedded_at) < ttl);
        if vectors.len() >= entries
            && !vectors.contains_key(&key)
            && let Some(oldest) = vectors
                .iter()
                .min_by_key(|(_, (embedded_at, _))| *embedded_at)
                .map(|(key, _)| key.clone())
        {
            vectors.remove(&oldest);
        }
        vectors.insert(key, (laravel::now().timestamp(), vector));
    }
}

fn age(embedded_at: Timestamp) -> SignedDuration {
    laravel::now().timestamp().duration_since(embedded_at)
}
