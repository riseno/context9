use std::collections::HashSet;

use context9_core::{ContextSnippet, SNIPPET_SEPARATOR, format_context};
use context9_parser::{count_tokens, truncate_to_tokens};

/// Keeps snippets in rank order while the text [`format_context`] makes of them fits
/// `token_budget`, skipping repeated content. The first snippet is always kept, cut to the budget
/// if it is larger.
pub fn pack(ranked: Vec<ContextSnippet>, token_budget: u32) -> Vec<ContextSnippet> {
    let separator = count_tokens(SNIPPET_SEPARATOR);
    let mut seen = HashSet::new();
    let mut used = 0;
    let mut packed = Vec::new();
    for mut snippet in ranked {
        let first = packed.is_empty();
        if first {
            cut(&mut snippet, token_budget);
        }
        let cost = rendered_tokens(&snippet) + if first { 0 } else { separator };
        if (first || used + cost <= token_budget) && seen.insert(snippet.content.clone()) {
            used += cost;
            packed.push(snippet);
        }
    }
    packed
}

fn rendered_tokens(snippet: &ContextSnippet) -> u32 {
    count_tokens(&format_context(std::slice::from_ref(snippet), None))
}

/// Shortens the code and content until the snippet renders within `budget`. Its title, source and
/// description stay whole: the parsers bound them well under the smallest budget.
fn cut(snippet: &mut ContextSnippet, budget: u32) {
    let whole = rendered_tokens(snippet);
    if whole <= budget {
        return;
    }
    let body = count_tokens(snippet.code.as_deref().unwrap_or(&snippet.content));
    let mut keep = budget.saturating_sub(whole - body);
    loop {
        snippet.content = truncate_to_tokens(&snippet.content, keep).to_owned();
        snippet.code = snippet
            .code
            .take()
            .map(|code| truncate_to_tokens(&code, keep).to_owned());
        // A fence grows with the backtick runs in its code, so one cut may not be enough.
        let over = rendered_tokens(snippet).saturating_sub(budget);
        if over == 0 || keep == 0 {
            break;
        }
        keep = keep.saturating_sub(over);
    }
    let cut = count_tokens(&snippet.content) + count_tokens(&snippet.description);
    snippet.token_count = snippet.token_count.min(cut.into());
}
