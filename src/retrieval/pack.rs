use std::collections::HashSet;

use context9_core::ContextSnippet;
use context9_parser::truncate_to_tokens;

/// Keeps snippets in rank order while they fit `token_budget`, skipping repeated content. The
/// first snippet is always kept, cut to the budget if it is larger.
pub fn pack(ranked: Vec<ContextSnippet>, token_budget: u32) -> Vec<ContextSnippet> {
    let budget = i64::from(token_budget);
    let mut seen = HashSet::new();
    let mut used = 0;
    let mut packed = Vec::new();
    for mut snippet in ranked {
        if packed.is_empty() && snippet.token_count > budget {
            snippet.content = truncate_to_tokens(&snippet.content, token_budget).to_owned();
            snippet.code = snippet
                .code
                .map(|code| truncate_to_tokens(&code, token_budget).to_owned());
            snippet.token_count = budget;
        }
        if used + snippet.token_count <= budget && seen.insert(snippet.content.clone()) {
            used += snippet.token_count;
            packed.push(snippet);
        }
    }
    packed
}
