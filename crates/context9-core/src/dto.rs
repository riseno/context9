use serde::{Deserialize, Serialize};

/// One library in `GET /v2/libs/search`, with upstream's keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub id: String,
    pub title: String,
    pub description: String,
    pub branch: String,
    pub last_update_date: String,
    pub state: String,
    pub total_tokens: i64,
    pub total_snippets: i64,
    // Absent rather than null: upstream's client labels a null trust score "Low", not "Unknown".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stars: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trust_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub benchmark_score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Indexed version labels besides the default one.
    #[serde(default)]
    pub versions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    #[serde(default)]
    pub search_filter_applied: bool,
}

/// One retrieved snippet, before it is rendered as text or JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextSnippet {
    /// `code` or `info`.
    pub kind: String,
    pub title: String,
    pub description: String,
    pub language: Option<String>,
    pub code: Option<String>,
    pub content: String,
    pub source_url: String,
    pub token_count: i64,
    /// The document's title.
    pub page_title: Option<String>,
    /// The document's path in the repository.
    pub source_file: String,
}
