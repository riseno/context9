use std::time::Duration;

use context9_core::SearchResponse;
use serde_json::Value;

/// A client for a context9 (or Context7-compatible) API, such as `http://127.0.0.1:8000/api`.
pub struct Api {
    base: String,
    client: reqwest::Client,
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The API answered with an error; the message is its `message`.
    #[error("{0}")]
    Answered(String),
    #[error("could not reach the context9 API at {url}: {error}")]
    Unreachable { url: String, error: String },
}

impl Api {
    pub fn new(base: &str) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("an HTTP client with a timeout");
        Self {
            base: base.trim_end_matches('/').to_owned(),
            client,
        }
    }

    pub async fn search(&self, query: &str, library_name: &str) -> Result<SearchResponse, ApiError> {
        let response = self
            .get("/v2/libs/search", &[("query", query), ("libraryName", library_name)])
            .await?;
        response.json().await.map_err(|error| self.unreachable(error))
    }

    pub async fn context(
        &self,
        library_id: &str,
        query: &str,
        language: Option<&str>,
        version: Option<&str>,
        tokens: Option<i64>,
    ) -> Result<String, ApiError> {
        let mut params = vec![("libraryId", library_id), ("query", query)];
        params.extend(language.map(|language| ("language", language)));
        params.extend(version.map(|version| ("version", version)));
        let tokens = tokens.map(|tokens| tokens.to_string());
        params.extend(tokens.as_deref().map(|tokens| ("tokens", tokens)));
        let response = self.get("/v2/context", &params).await?;
        response.text().await.map_err(|error| self.unreachable(error))
    }

    /// A successful response, or the API's error `message`.
    async fn get(&self, path: &str, params: &[(&str, &str)]) -> Result<reqwest::Response, ApiError> {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .query(params)
            .send()
            .await
            .map_err(|error| self.unreachable(error))?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body: Value = response.json().await.unwrap_or_default();
        let message = body["message"].as_str().map_or_else(
            || format!("the context9 API answered HTTP {}", status.as_u16()),
            str::to_owned,
        );
        Err(ApiError::Answered(message))
    }

    fn unreachable(&self, error: reqwest::Error) -> ApiError {
        ApiError::Unreachable {
            url: self.base.clone(),
            error: error.to_string(),
        }
    }
}
