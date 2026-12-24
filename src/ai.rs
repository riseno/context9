//! Embeddings through the framework's AI providers. Two things stay ours: the nomic task prefixes
//! (the framework's document and query hints only reach Gemini and Nova) and the dimension check.
//! The framework client does not retry: indexing relies on the workflow step's retries, and a
//! failed query embedding is an error the client retries.

use laravel::config::Env;
use laravel::config::ai::{Ai, OpenAiCompatible};
use laravel::db::Vector;
use laravel::http::client::PendingRequest;
use laravel::http::client::reqwest::Url;
use laravel::time::ToSpan;

use crate::config::embeddings::Embeddings;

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
/// each text by `input`; errors when a vector is not `EMBEDDINGS_DIMENSIONS` long.
pub async fn embed(texts: &[String], input: Input) -> laravel::Result<Vec<Vector>> {
    let config = Embeddings::current();
    let prefix = match input {
        Input::Document => &config.document_prefix,
        Input::Query => &config.query_prefix,
    };
    let (seconds, provider) = match input {
        Input::Document => (config.timeout_seconds, EMBEDDINGS_PROVIDER),
        // An agent is waiting on the answer.
        Input::Query if !config.query_url.is_empty() => (config.query_timeout_seconds, QUERY_EMBEDDINGS_PROVIDER),
        Input::Query => (config.query_timeout_seconds, EMBEDDINGS_PROVIDER),
    };
    let timeout = i64::try_from(seconds).unwrap_or(i64::MAX);
    // The framework's embedding cache stays off: it is keyed by input text and expires.
    let response = laravel::ai::embeddings(texts.iter().map(|text| format!("{prefix}{text}")))
        .provider(provider)
        .model(&config.model)
        .batch(config.batch_size.max(1))
        .timeout(timeout.seconds())
        .without_cache()
        .await?;
    tracing::debug!(
        texts = texts.len(),
        input_tokens = response.usage.input_tokens,
        "embedded"
    );
    response
        .embeddings
        .into_iter()
        .map(|embedding| match embedding.dimensions() {
            dimensions if dimensions == config.dimensions => Ok(Vector::from(embedding.into_vec())),
            dimensions => Err(laravel::Error::msg(format!(
                "expected {}-dimensional embeddings from {}, got {dimensions}",
                config.dimensions, config.model
            ))),
        })
        .collect()
}
