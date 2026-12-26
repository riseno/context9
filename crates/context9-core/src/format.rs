use crate::{ContextSnippet, SearchResult};

pub const NOT_FOUND_TEXT: &str =
    "No documentation found for this library ID. Look up a valid ID with resolve-library-id first.";
const NO_LIBRARIES_TEXT: &str = "No documentation libraries found matching your query.";

const RESULT_SEPARATOR: &str = "\n----------\n";
/// Between two snippets of [`format_context`].
pub const SNIPPET_SEPARATOR: &str = "\n\n--------------------------------\n\n";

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

/// The `query-docs` text: snippets in rank order, after the version note if there is one.
pub fn format_context(snippets: &[ContextSnippet], note: Option<&str>) -> String {
    let body = snippets
        .iter()
        .map(format_snippet)
        .collect::<Vec<_>>()
        .join(SNIPPET_SEPARATOR);
    match note {
        Some(note) => format!("Note: {note}.\n\n{body}"),
        None => body,
    }
}

fn format_snippet(snippet: &ContextSnippet) -> String {
    let mut text = format!("### {}\n\nSource: {}\n\n", snippet.title, snippet.source_url);
    match &snippet.code {
        Some(code) => {
            if !snippet.description.is_empty() {
                text.push_str(&snippet.description);
                text.push_str("\n\n");
            }
            let language = snippet.language.as_deref().unwrap_or_default();
            // A fence longer than any backtick run in the code, so a ``` line inside doesn't close it.
            let longest_run = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
            let fence = "`".repeat(longest_run.max(2) + 1);
            text.push_str(&format!("{fence}{language}\n{code}\n{fence}"));
        }
        None => text.push_str(&snippet.content),
    }
    text
}
