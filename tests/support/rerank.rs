//! Ranked entries for the reranker's tests.

use app::retrieval::rank::Ranked;
use context9_core::ContextSnippet;

pub fn entry(title: &str, content: &str) -> Ranked {
    Ranked {
        snippet: ContextSnippet {
            kind: "info".to_owned(),
            title: title.to_owned(),
            description: String::new(),
            language: None,
            code: None,
            content: content.to_owned(),
            source_url: String::new(),
            token_count: 10,
            page_title: None,
            source_file: "docs/guide.md".to_owned(),
        },
        document_id: 1,
        score: 0.0,
    }
}

pub fn five() -> Vec<Ranked> {
    ["a", "b", "c", "d", "e"]
        .iter()
        .map(|title| entry(title, &format!("About {title}.")))
        .collect()
}

pub fn titles(ranked: &[Ranked]) -> Vec<&str> {
    ranked.iter().map(|entry| entry.snippet.title.as_str()).collect()
}
