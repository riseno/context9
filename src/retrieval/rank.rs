//! How retrieval orders the snippets its rankings found, and what it knows about a snippet
//! beyond its scores.

use std::collections::{HashMap, HashSet};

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

/// Words that, read from a word's start, make a query a version question.
const VERSION_WORDS: [&str; 11] = [
    "changelog",
    "releas",
    "version",
    "what's new",
    "whats new",
    "changed in",
    "breaking change",
    "deprecat",
    "removed",
    "migrat",
    "upgrad",
];

/// Whether `query` may ask about versions, case aside: from the start of a word it reads one of
/// [`VERSION_WORDS`] or a number (`15`, `2.0`, `v3`). Wide on purpose: a query taken for a
/// version question only keeps release history at its full score, while a version question
/// missed has its answer, the history, weighed down.
pub fn is_version_query(query: &str) -> bool {
    let query = query.to_lowercase();
    query.char_indices().any(|(at, _)| {
        let word_start = !query[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_');
        let rest = &query[at..];
        word_start
            && (VERSION_WORDS.iter().any(|word| rest.starts_with(word))
                || rest
                    .strip_prefix('v')
                    .unwrap_or(rest)
                    .starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// The share of `title`'s words of three or more characters that `query` holds too, case and a
/// plural `s` aside; 0.0 when the title has none.
pub fn title_overlap(query: &str, title: &str) -> f64 {
    fn stems(text: &str) -> HashSet<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .filter(|word| word.chars().count() >= 3)
            .map(|word| {
                let word = word.to_lowercase();
                word.strip_suffix('s').map(str::to_owned).unwrap_or(word)
            })
            .collect()
    }
    let title = stems(title);
    if title.is_empty() {
        return 0.0;
    }
    title.intersection(&stems(query)).count() as f64 / title.len() as f64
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

/// What a fused score is multiplied by: `boost` for a snippet in the requested language, else 1.
/// A factor, not an addend, so the language reorders near scores without lifting a 100th place
/// over a first.
pub fn language_weight(language_matches: bool, boost: f64) -> f64 {
    if language_matches { boost } else { 1.0 }
}

/// `rows` best first by score, ties in their order. Release history is weighed down unless
/// `query` asks about versions; a title sharing the query's words, and a snippet in the requested
/// `language`, are boosted.
pub fn order(mut rows: Vec<Ranked>, query: &str, language: Option<&str>, tuning: &Retrieval) -> Vec<Ranked> {
    let asks_version = is_version_query(query);
    for row in &mut rows {
        if !asks_version && is_history(&row.snippet.source_file) {
            row.score *= tuning.history_weight;
        }
        let in_language = language
            .zip(row.snippet.language.as_deref())
            .is_some_and(|(asked, own)| asked.eq_ignore_ascii_case(own));
        row.score *= language_weight(in_language, tuning.language_boost);
        row.score += tuning.title_boost * title_overlap(query, &row.snippet.title);
    }
    rows.sort_by(|a, b| b.score.total_cmp(&a.score));
    rows
}

/// The first `per_section` code and the first `per_section` prose entries of each section, a
/// document's snippets of one title, in order; `0` keeps them all. A section's code blocks and
/// prose would otherwise fill an answer, while one snippet a section would drop the code of a
/// section whose prose ranks first.
pub fn collapse_sections(ranked: Vec<Ranked>, per_section: usize) -> Vec<Ranked> {
    if per_section == 0 {
        return ranked;
    }
    let mut counts: HashMap<(u64, String, String), usize> = HashMap::new();
    ranked
        .into_iter()
        .filter(|entry| {
            let count = counts
                .entry((
                    entry.document_id,
                    entry.snippet.title.clone(),
                    entry.snippet.kind.clone(),
                ))
                .or_default();
            *count += 1;
            *count <= per_section
        })
        .collect()
}
