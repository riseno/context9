//! Jupyter notebooks: Markdown cells as prose, code cells as fenced code; outputs are skipped.

use serde_json::Value;

use crate::{ParseOptions, ParsedDoc, parse_markdown};

const MAX_CELLS: usize = 10_000;

/// Invalid JSON, or a notebook without a `cells` list, gives an empty document. serde_json's
/// recursion limit refuses absurdly nested input.
pub fn parse_ipynb(source: &str, options: &ParseOptions) -> ParsedDoc {
    let notebook = serde_json::from_str::<Value>(source).unwrap_or_default();
    let Some(cells) = notebook.get("cells").and_then(Value::as_array) else {
        return ParsedDoc {
            title: None,
            snippets: Vec::new(),
        };
    };
    let language = ["/metadata/language_info/name", "/metadata/kernelspec/language"]
        .into_iter()
        .find_map(|pointer| notebook.pointer(pointer).and_then(Value::as_str))
        .and_then(|name| name.split_whitespace().next())
        .filter(|name| {
            name.len() <= 30
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_' | '.'))
        })
        .unwrap_or("python");

    let mut markdown = String::new();
    for cell in cells.iter().take(MAX_CELLS) {
        let Some(text) = cell.get("source").and_then(cell_source) else {
            continue;
        };
        match cell.get("cell_type").and_then(Value::as_str) {
            Some("markdown") => markdown.push_str(&text),
            Some("code") => {
                let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let fence = "`".repeat(longest.max(2) + 1);
                markdown.push_str(&format!("{fence}{language}\n{}\n{fence}", text.trim_end()));
            }
            _ => continue,
        }
        markdown.push_str("\n\n");
    }
    parse_markdown(&markdown, options)
}

/// A cell's `source`: one string, or a list of strings to join.
fn cell_source(source: &Value) -> Option<String> {
    match source {
        Value::String(text) => Some(text.clone()),
        Value::Array(lines) => Some(lines.iter().filter_map(Value::as_str).collect()),
        _ => None,
    }
}
