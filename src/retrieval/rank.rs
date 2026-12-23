//! How retrieval orders the snippets its rankings found, and what it knows about a snippet
//! beyond its scores.

use std::collections::HashMap;

use context9_core::ContextSnippet;

use crate::config::retrieval::Retrieval;

/// Directory names and file stems of release history.
const HISTORY_WORDS: [&str; 9] = [
    "changes",
    "changelog",
    "history",
    "news",
    "releases",
    "release-notes",
    "release_notes",
    "whatsnew",
    "whats-new",
];

/// Whether `path` is release history: one of its directories, or its file name without the last
/// extension, is a history word, case aside. `docs/releases/5.0.txt` and `CHANGES.rst` are;
/// `docs/releasing.md` and `src/history_view.rs` are not.
pub fn is_history(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    dirs.split('/')
        .chain([stem])
        .any(|part| HISTORY_WORDS.iter().any(|word| part.eq_ignore_ascii_case(word)))
}

/// A snippet a ranking found, with its document and the score it is ordered by.
#[derive(Debug, Clone)]
pub struct Ranked {
    pub snippet: ContextSnippet,
    pub document_id: u64,
    pub score: f64,
}

/// Reciprocal rank fusion of a snippet's places in the vector and full-text rankings (`None`:
/// not in that ranking).
pub fn fuse(vector_rank: Option<i64>, fts_rank: Option<i64>, tuning: &Retrieval) -> f64 {
    let part = |weight: f64, rank: Option<i64>| rank.map_or(0.0, |rank| weight / (tuning.rrf_k + rank as f64));
    part(tuning.vector_weight, vector_rank) + part(tuning.fts_weight, fts_rank)
}

/// `rows` best first by score, a snippet in the requested `language` boosted; ties keep their
/// order.
pub fn order(mut rows: Vec<Ranked>, language: Option<&str>, tuning: &Retrieval) -> Vec<Ranked> {
    if let Some(language) = language.map(str::to_lowercase) {
        for row in &mut rows {
            if row
                .snippet
                .language
                .as_deref()
                .is_some_and(|own| own.to_lowercase() == language)
            {
                row.score += tuning.language_boost;
            }
        }
    }
    rows.sort_by(|a, b| b.score.total_cmp(&a.score));
    rows
}

/// The first `per_section` entries of each section, a document's snippets of one title, in order;
/// `0` keeps them all. A section's code blocks and prose would otherwise fill an answer.
pub fn collapse_sections(ranked: Vec<Ranked>, per_section: usize) -> Vec<Ranked> {
    if per_section == 0 {
        return ranked;
    }
    let mut counts: HashMap<(u64, String), usize> = HashMap::new();
    ranked
        .into_iter()
        .filter(|entry| {
            let count = counts
                .entry((entry.document_id, entry.snippet.title.clone()))
                .or_default();
            *count += 1;
            *count <= per_section
        })
        .collect()
}
