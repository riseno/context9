use std::cell::LazyCell;

use crate::{ContextSnippet, SearchResult};

pub const NOT_FOUND_TEXT: &str =
    "No documentation found for this library ID. Look up a valid ID with resolve-library-id first.";
const NO_LIBRARIES_TEXT: &str = "No documentation libraries found matching your query.";

const RESULT_SEPARATOR: &str = "\n----------\n";
/// Between two sections of [`format_context`].
const SNIPPET_SEPARATOR: &str = "\n\n--------------------------------\n\n";

/// The `resolve-library-id` text: one block of `- Key: value` lines per library.
pub fn format_search_results(results: &[SearchResult]) -> String {
    if results.is_empty() {
        return NO_LIBRARIES_TEXT.to_owned();
    }
    results
        .iter()
        .map(format_result)
        .collect::<Vec<_>>()
        .join(RESULT_SEPARATOR)
}

/// Owner-supplied fields are put on one line, so they can't add lines or results of their own.
fn format_result(result: &SearchResult) -> String {
    let mut lines = vec![
        format!("- Title: {}", one_line(&result.title)),
        format!("- Library ID: {}", result.id),
        format!("- Description: {}", one_line(&result.description)),
    ];
    // -1 stands for a library not indexed yet; upstream's client leaves the line out too.
    if result.total_snippets != -1 {
        lines.push(format!("- Code Snippets: {}", result.total_snippets));
    }
    lines.push(format!("- Source Reputation: {}", reputation(result.trust_score)));
    if let Some(score) = result.benchmark_score.filter(|score| *score > 0.0) {
        lines.push(format!("- Benchmark Score: {score}"));
    }
    if let Some(source) = &result.source {
        lines.push(format!("- Source: {}", one_line(source)));
    }
    lines.join("\n")
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The Source Reputation class of a trust score (0 to 10).
pub fn reputation(trust_score: Option<f64>) -> &'static str {
    match trust_score {
        Some(score) if score >= 7.0 => "High",
        Some(score) if score >= 4.0 => "Medium",
        Some(score) if score >= 0.0 => "Low",
        _ => "Unknown",
    }
}

/// The `query-docs` text, after the version note if there is one: one block per section (a source
/// URL and a title), its prose before its code, in the order of each section's first snippet. A
/// code snippet's description is left out when the section's prose already says it.
pub fn format_context(snippets: &[ContextSnippet], note: Option<&str>) -> String {
    let mut sections: Vec<Vec<&ContextSnippet>> = Vec::new();
    for snippet in snippets {
        let same = |section: &&mut Vec<&ContextSnippet>| {
            section[0].source_url == snippet.source_url && section[0].title == snippet.title
        };
        match sections.iter_mut().find(same) {
            Some(section) => section.push(snippet),
            None => sections.push(vec![snippet]),
        }
    }
    let body = sections
        .into_iter()
        .map(format_section)
        .collect::<Vec<_>>()
        .join(SNIPPET_SEPARATOR);
    match note {
        Some(note) => format!("Note: {note}.\n\n{body}"),
        None => body,
    }
}

fn format_section(mut snippets: Vec<&ContextSnippet>) -> String {
    snippets.sort_by_key(|snippet| snippet.code.is_some());
    let mut parts = vec![
        format!("### {}", snippets[0].title),
        format!("Source: {}", snippets[0].source_url),
    ];
    // Spacing aside, as parsers wrap a description and its prose differently. An empty description
    // is in any prose.
    let prose: Vec<&str> = snippets
        .iter()
        .filter(|snippet| snippet.code.is_none())
        .map(|snippet| snippet.content.as_str())
        .collect();
    // Lazy, as most sections have no code to compare it with.
    let prose = LazyCell::new(|| one_line(&prose.join(" ")));
    for snippet in snippets {
        let Some(code) = &snippet.code else {
            parts.push(snippet.content.clone());
            continue;
        };
        if !prose.contains(&one_line(&snippet.description)) {
            parts.push(snippet.description.clone());
        }
        let language = snippet.language.as_deref().unwrap_or_default();
        // A fence longer than any backtick run in the code, so a ``` line inside doesn't close it.
        let longest_run = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest_run.max(2) + 1);
        parts.push(format!("{fence}{language}\n{code}\n{fence}"));
    }
    parts.join("\n\n")
}
