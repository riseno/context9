//! MDX: Markdown with ESM statements and JSX components, reduced to its Markdown.

use crate::{ParseOptions, ParsedDoc, parse_markdown, split_front_matter};

/// A multi-line `import` or `export` statement ends within this many lines, or it isn't one.
const MAX_STATEMENT_LINES: usize = 50;
/// How far into the text a JSX tag's closing `>` (or an inline code span's end) may be.
const MAX_LOOKAHEAD: usize = 2000;

/// Drops `import`/`export` statements, `{/* comments */}` and the tags of JSX components
/// (capitalized or dotted names) outside code, keeping their children, then parses the rest as
/// Markdown. Lowercase HTML is left to CommonMark. Unterminated constructs stay as text.
pub fn parse_mdx(source: &str, options: &ParseOptions) -> ParsedDoc {
    parse_markdown(&to_markdown(source), options)
}

#[derive(Clone, Copy)]
enum Statement {
    Import,
    Export,
}

fn to_markdown(source: &str) -> String {
    let body = split_front_matter(source).1;
    let mut out = source[..source.len() - body.len()].to_owned();
    let mut prose = String::new();
    // The fence's character, run length and indentation.
    let mut fence: Option<(char, usize, usize)> = None;
    let mut statement: Option<(Statement, usize)> = None;

    for line in body.split_inclusive('\n') {
        if let Some((marker, run, indent)) = fence {
            out.push_str(dedent(line, indent));
            if closes_fence(line, marker, run) {
                fence = None;
            }
            continue;
        }
        let blank = line.trim().is_empty();
        if let Some((kind, lines)) = statement.as_mut() {
            *lines += 1;
            let ended = match kind {
                Statement::Import => blank || ends_import(line),
                Statement::Export => blank,
            };
            if ended || *lines >= MAX_STATEMENT_LINES {
                statement = None;
            }
            if !blank {
                continue;
            }
        }
        if line.starts_with("import ") || line.starts_with("import{") {
            if !ends_import(line) {
                statement = Some((Statement::Import, 1));
            }
            continue;
        }
        if line.starts_with("export ") {
            if !line.trim_end().ends_with([';', '\'', '"']) {
                statement = Some((Statement::Export, 1));
            }
            continue;
        }
        if let Some(open) = opens_fence(line) {
            out.push_str(&strip_jsx(&std::mem::take(&mut prose)));
            out.push_str(dedent(line, open.2));
            fence = Some(open);
            continue;
        }
        prose.push_str(&cap_indent(line));
    }
    out.push_str(&strip_jsx(&prose));
    out
}

fn ends_import(line: &str) -> bool {
    line.contains(" from ") || line.trim_end().ends_with([';', '\'', '"'])
}

fn opens_fence(line: &str) -> Option<(char, usize, usize)> {
    let trimmed = line.trim_start_matches(' ');
    let marker = trimmed.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let run = trimmed.len() - trimmed.trim_start_matches(marker).len();
    let info = &trimmed[run..];
    (run >= 3 && !(marker == '`' && info.contains('`'))).then_some((marker, run, line.len() - trimmed.len()))
}

fn closes_fence(line: &str, marker: char, run: usize) -> bool {
    let trimmed = line.trim_start_matches(' ');
    let rest = trimmed.trim_start_matches(marker);
    trimmed.len() - rest.len() >= run && rest.trim().is_empty()
}

fn dedent(line: &str, indent: usize) -> &str {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    &line[spaces.min(indent)..]
}

/// MDX has no indented code blocks, so indentation past three spaces (often a JSX child's) is
/// cut to three, which CommonMark reads as prose or a list continuation.
fn cap_indent(line: &str) -> String {
    let content = line.trim_start_matches([' ', '\t']);
    let width: usize = line[..line.len() - content.len()]
        .chars()
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    format!("{}{content}", " ".repeat(width.min(3)))
}

fn strip_jsx(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // Once a `{/*` has no `*/}` after it, no later one has either.
    let mut comments_close = true;
    while let Some(start) = rest.find(['<', '{', '`']) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if rest.starts_with('`') {
            let len = inline_code_len(rest);
            out.push_str(&rest[..len]);
            rest = &rest[len..];
            continue;
        }
        if comments_close && rest.starts_with("{/*") {
            match rest.find("*/}") {
                Some(end) => {
                    rest = &rest[end + 3..];
                    continue;
                }
                None => comments_close = false,
            }
        }
        if let Some(len) = jsx_tag_len(rest) {
            rest = &rest[len..];
            continue;
        }
        out.push_str(&rest[..1]);
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

/// The length of the inline code span `text` starts with, or of its backticks alone when the
/// span doesn't close nearby.
fn inline_code_len(text: &str) -> usize {
    let run = text.len() - text.trim_start_matches('`').len();
    let window = &text[run..text.floor_char_boundary(run + MAX_LOOKAHEAD)];
    match window.find(&text[..run]) {
        Some(end) => run + end + run,
        None => run,
    }
}

/// The length of the JSX component tag (`<Name …>`, `</Name>`, `<Name … />`) `text` starts with.
fn jsx_tag_len(text: &str) -> Option<usize> {
    let name_start = if text.starts_with("</") { 2 } else { 1 };
    let name_len = text[name_start..]
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':')))
        .unwrap_or(text.len() - name_start);
    let name = &text[name_start..name_start + name_len];
    if !(name.starts_with(|c: char| c.is_ascii_uppercase()) || name.contains('.')) {
        return None;
    }
    let mut quote = None;
    let mut depth = 0usize;
    for (index, c) in text.char_indices().skip(name_start + name_len) {
        if index > MAX_LOOKAHEAD {
            return None;
        }
        match (quote, c) {
            (Some(open), c) if c == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') => depth = depth.saturating_sub(1),
            (None, '>') if depth == 0 => return Some(index + 1),
            (None, '<') if depth == 0 => return None,
            _ => {}
        }
    }
    None
}
