use std::collections::HashSet;

use context9_core::ContextSnippet;

/// Keeps snippets in rank order while they fit `token_budget`, skipping repeated content. The
/// first snippet is always kept.
pub fn pack(ranked: Vec<ContextSnippet>, token_budget: u32) -> Vec<ContextSnippet> {
    let mut seen = HashSet::new();
    let mut used = 0;
    let mut packed = Vec::new();
    for snippet in ranked {
        let fits = packed.is_empty() || used + snippet.token_count <= i64::from(token_budget);
        if fits && seen.insert(snippet.content.clone()) {
            used += snippet.token_count;
            packed.push(snippet);
        }
    }
    packed
}
