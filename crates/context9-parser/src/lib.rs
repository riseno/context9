//! Documentation files to code and info snippets. Pure functions, no I/O.

mod adoc;
mod example;
mod format;
mod html;
mod ipynb;
mod mdx;
mod openapi;
mod rdoc;
mod rst;

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::Serialize;

pub use adoc::parse_adoc;
pub use example::{example_language, parse_example};
pub use format::{Format, parse};
pub use html::{HtmlMeta, html_links, html_meta, parse_html};
pub use ipynb::parse_ipynb;
pub use mdx::parse_mdx;
pub use openapi::{OpenapiInfo, openapi_info, parse_openapi};
pub use rdoc::parse_rdoc;
pub use rst::parse_rst;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnippetKind {
    Code,
    Info,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snippet {
    pub kind: SnippetKind,
    /// The nearest heading, else the document title, else empty.
    pub title: String,
    /// The prose paragraph directly before a code block (at most 500 characters), else empty.
    pub description: String,
    /// The first word of the fence's info string.
    pub language: Option<String>,
    /// The code, for `Code` snippets.
    pub code: Option<String>,
    /// `Code`: the code. `Info`: the section's prose, as Markdown.
    pub content: String,
    pub token_count: u32,
    /// GitHub-style slug of the nearest heading.
    pub anchor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParsedDoc {
    /// Front matter `title`, else the first H1.
    pub title: Option<String>,
    pub snippets: Vec<Snippet>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ParseOptions {
    /// Prose sections longer than this split at block boundaries. Code blocks and single prose
    /// blocks are never split; past `MAX_CONTENT_TOKENS` they are cut.
    pub max_snippet_tokens: u32,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_snippet_tokens: 800,
        }
    }
}

/// Snippet content past this is cut, so one snippet fits an answer's token budget and Postgres'
/// 1 MB tsvector limit.
const MAX_CONTENT_TOKENS: u32 = 4000;
const MIN_PROSE_CHARS: usize = 40;
const MAX_DESCRIPTION_CHARS: usize = 500;
pub const MAX_TITLE_CHARS: usize = 200;
/// Links listed from one page.
const MAX_LINKS: usize = 5000;
/// A longer line ends an AsciiDoc or RDoc file.
const MAX_LINE_CHARS: usize = 100_000;
/// How far AsciiDoc and RDoc markup is looked for around a bracket, so a long line parses in
/// linear time.
const MAX_MARKUP_BYTES: usize = 2000;

// ponytail: 4 bytes per token approximates BPE tokenizers; swap for a real tokenizer if budgets drift.
pub fn count_tokens(text: &str) -> u32 {
    u32::try_from(text.len().div_ceil(4)).unwrap_or(u32::MAX)
}

/// The longest prefix of `text` within `tokens`, by `count_tokens`' estimate.
pub fn truncate_to_tokens(text: &str, tokens: u32) -> &str {
    &text[..text.floor_char_boundary(tokens as usize * 4)]
}

pub fn parse_markdown(source: &str, options: &ParseOptions) -> ParsedDoc {
    // Postgres text cannot hold NUL, and CommonMark replaces it with U+FFFD anyway.
    let source = source.replace('\0', "\u{FFFD}");
    let (front_title, body) = split_front_matter(&source);

    let mut doc = Sections::new(body, options.max_snippet_tokens);
    let mut depth = 0usize;
    let mut top: Option<(Range<usize>, bool)> = None;
    let mut nested_code: Vec<Range<usize>> = Vec::new();
    let mut heading: Option<(HeadingLevel, String)> = None;
    let mut code: Option<(Option<String>, String, Range<usize>)> = None;

    for (event, range) in Parser::new_ext(body, Options::ENABLE_TABLES).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    let prose = matches!(tag, Tag::Paragraph | Tag::List(_) | Tag::BlockQuote(_) | Tag::Table(_));
                    if !prose && !matches!(tag, Tag::CodeBlock(_)) {
                        doc.last_paragraph = None;
                    }
                    top = Some((range.clone(), prose));
                }
                match tag {
                    Tag::Heading { level, .. } => {
                        doc.flush_section();
                        heading = Some((level, String::new()));
                    }
                    Tag::CodeBlock(kind) => {
                        // `rust,no_run` names Rust with rustdoc's attributes.
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split(|c: char| c.is_whitespace() || c == ',')
                                .next()
                                .map(str::to_owned),
                            CodeBlockKind::Indented => None,
                        };
                        code = Some((language, String::new(), range));
                    }
                    _ => {}
                }
                depth += 1;
            }
            Event::End(tag) => {
                depth = depth.saturating_sub(1);
                match tag {
                    TagEnd::Heading(_) => {
                        if let Some((level, text)) = heading.take() {
                            doc.set_heading(level, text.trim());
                        }
                    }
                    TagEnd::CodeBlock => {
                        if let Some((language, text, range)) = code.take() {
                            doc.push_code(language, text.trim_end());
                            nested_code.push(range);
                        }
                    }
                    TagEnd::Paragraph => {
                        doc.last_paragraph = Some(body[range].split_whitespace().collect::<Vec<_>>().join(" "));
                    }
                    _ => {}
                }
                if depth == 0 {
                    if let Some((range, true)) = top.take() {
                        doc.push_prose(range, &nested_code);
                    }
                    nested_code.clear();
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, buffer)) = heading.as_mut() {
                    buffer.push_str(&text);
                } else if let Some((_, buffer, _)) = code.as_mut() {
                    buffer.push_str(&text);
                }
            }
            _ => {}
        }
    }
    doc.flush_section();

    let title = front_title.or(doc.first_h1);
    let mut snippets = doc.snippets;
    if let Some(title) = &title {
        for snippet in snippets.iter_mut().filter(|snippet| snippet.title.is_empty()) {
            snippet.title.clone_from(title);
        }
    }
    cap_snippets(ParsedDoc { title, snippets })
}

/// Every field fit to store and to answer with: titles on one line of at most 200 characters,
/// descriptions of 500, content and code cut to `MAX_CONTENT_TOKENS`, NUL replaced, the language
/// a safe fence word or none, and `token_count` recomputed. Every parser's output goes through
/// this. Idempotent.
pub fn cap_snippets(mut doc: ParsedDoc) -> ParsedDoc {
    doc.title = doc.title.and_then(|title| clean(&title, MAX_TITLE_CHARS));
    for snippet in &mut doc.snippets {
        snippet.title = clean(&snippet.title, MAX_TITLE_CHARS).unwrap_or_default();
        snippet.description = clean(&snippet.description, MAX_DESCRIPTION_CHARS).unwrap_or_default();
        snippet.language = snippet.language.as_deref().and_then(fence_language).map(str::to_owned);
        replace_nul(&mut snippet.content);
        snippet
            .content
            .truncate(truncate_to_tokens(&snippet.content, MAX_CONTENT_TOKENS).len());
        if let Some(code) = &mut snippet.code {
            replace_nul(code);
            code.truncate(truncate_to_tokens(code, MAX_CONTENT_TOKENS).len());
        }
        snippet.token_count = count_tokens(&snippet.content) + count_tokens(&snippet.description);
    }
    doc
}

/// Postgres text cannot hold NUL; CommonMark reads it as U+FFFD.
fn replace_nul(text: &mut String) {
    if text.contains('\0') {
        *text = text.replace('\0', "\u{FFFD}");
    }
}

struct Sections<'a> {
    body: &'a str,
    max_tokens: u32,
    title: String,
    anchor: Option<String>,
    prose: Vec<String>,
    last_paragraph: Option<String>,
    first_h1: Option<String>,
    snippets: Vec<Snippet>,
}

impl<'a> Sections<'a> {
    fn new(body: &'a str, max_tokens: u32) -> Self {
        Self {
            body,
            max_tokens,
            title: String::new(),
            anchor: None,
            prose: Vec::new(),
            last_paragraph: None,
            first_h1: None,
            snippets: Vec::new(),
        }
    }

    fn set_heading(&mut self, level: HeadingLevel, text: &str) {
        // Cut here rather than in `cap_snippets` so the anchor is the slug of the title shown.
        let mut text = text.to_owned();
        truncate_chars(&mut text, MAX_TITLE_CHARS);
        let text = &text;
        if level == HeadingLevel::H1 && self.first_h1.is_none() && !text.is_empty() {
            self.first_h1 = Some(text.to_owned());
        }
        self.title = text.to_owned();
        self.anchor = Some(slug(text)).filter(|anchor| !anchor.is_empty());
        self.last_paragraph = None;
    }

    fn push_code(&mut self, language: Option<String>, code: &str) {
        let description = self.last_paragraph.take().unwrap_or_default();
        if code.trim().is_empty() {
            return;
        }
        self.snippets.push(Snippet {
            kind: SnippetKind::Code,
            title: self.title.clone(),
            token_count: 0,
            description,
            language,
            code: Some(code.to_owned()),
            content: code.to_owned(),
            anchor: self.anchor.clone(),
        });
    }

    /// Adds a top-level prose block's source, without the code blocks nested in it.
    fn push_prose(&mut self, range: Range<usize>, nested_code: &[Range<usize>]) {
        let mut text = String::new();
        let mut start = range.start;
        for code in nested_code
            .iter()
            .filter(|code| code.start >= range.start && code.end <= range.end)
        {
            text.push_str(&self.body[start..code.start]);
            start = code.end;
        }
        text.push_str(&self.body[start..range.end]);
        let text = text.trim();
        if !text.is_empty() {
            self.prose.push(text.to_owned());
        }
    }

    fn flush_section(&mut self) {
        let blocks = std::mem::take(&mut self.prose);
        if blocks.iter().map(|block| block.chars().count()).sum::<usize>() < MIN_PROSE_CHARS {
            return;
        }
        let mut chunk = String::new();
        for block in blocks {
            if !chunk.is_empty() && count_tokens(&chunk) + count_tokens(&block) > self.max_tokens {
                self.push_info(std::mem::take(&mut chunk));
            }
            if !chunk.is_empty() {
                chunk.push_str("\n\n");
            }
            chunk.push_str(&block);
        }
        self.push_info(chunk);
    }

    fn push_info(&mut self, content: String) {
        self.snippets.push(Snippet {
            kind: SnippetKind::Info,
            title: self.title.clone(),
            description: String::new(),
            language: None,
            code: None,
            token_count: 0,
            content,
            anchor: self.anchor.clone(),
        });
    }
}

/// Splits leading `---` YAML front matter from the body and reads its `title`.
fn split_front_matter(source: &str) -> (Option<String>, &str) {
    let Some(rest) = source.strip_prefix("---\n").or_else(|| source.strip_prefix("---\r\n")) else {
        return (None, source);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if matches!(line.trim_end(), "---" | "...") {
            let title = rest[..offset]
                .lines()
                .find_map(|line| line.strip_prefix("title:"))
                .map(|value| value.trim().trim_matches(['"', '\'']).to_owned())
                .filter(|value| !value.is_empty());
            return (title, &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, source)
}

// ponytail: no `-1` suffixes for repeated headings, as GitHub adds; the link still lands on the first.
pub(crate) fn slug(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// The lines of `source`, up to the first over `MAX_LINE_CHARS`.
pub(crate) fn bounded_lines(source: &str) -> impl Iterator<Item = &str> {
    source.lines().take_while(|line| line.chars().count() <= MAX_LINE_CHARS)
}

/// An AsciiDoc or RDoc heading, `== Section`, as its level and text.
pub(crate) fn equals_heading(line: &str) -> Option<(usize, &str)> {
    let level = line.len() - line.trim_start_matches('=').len();
    let title = line[level..].strip_prefix(' ')?.trim();
    ((1..=6).contains(&level) && !title.is_empty()).then_some((level, title))
}

/// `line`, a line of AsciiDoc or RDoc prose, with a ``` or `~~~` that starts it (after any list
/// marker) escaped, so it opens no Markdown code block.
pub(crate) fn escape_fence(mut line: String) -> String {
    let marker = |c: char| c.is_ascii_digit() || " \t-*+>.".contains(c);
    let body = line.trim_start_matches(marker);
    if body.starts_with("```") || body.starts_with("~~~") {
        line.insert(line.len() - body.len(), '\\');
    }
    line
}

/// Indentation past three spaces cut to three, so CommonMark reads the line as prose or a list
/// continuation rather than an indented code block, which MDX and reStructuredText don't have.
pub(crate) fn cap_indent(line: &str) -> String {
    let content = line.trim_start_matches([' ', '\t']);
    let width: usize = line[..line.len() - content.len()]
        .chars()
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum();
    format!("{}{content}", " ".repeat(width.min(3)))
}

/// A backtick fence longer than any backtick run in `code`.
pub(crate) fn fence_for(code: &str) -> String {
    let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

/// A fence info word that can't break the fence: at most 30 letters, digits or `+#-_.`.
pub(crate) fn fence_language(name: &str) -> Option<&str> {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '#' | '-' | '_' | '.');
    (!name.is_empty() && name.len() <= 30 && name.chars().all(safe)).then_some(name)
}

/// The destination of every link, in document order, at most 5000. Images are left out.
pub fn markdown_links(source: &str) -> Vec<String> {
    Parser::new(source)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.trim().to_owned()),
            _ => None,
        })
        .take(MAX_LINKS)
        .collect()
}

/// An `llms.txt` file's H1 and the first line of its first blockquote, its summary.
pub fn llms_summary(source: &str) -> (Option<String>, Option<String>) {
    let title = source.lines().find_map(|line| line.strip_prefix("# "));
    let summary = source.lines().find_map(|line| line.trim_start().strip_prefix('>'));
    (
        title.and_then(|title| clean(title, MAX_TITLE_CHARS)),
        summary.and_then(|summary| clean(summary, MAX_DESCRIPTION_CHARS)),
    )
}

/// One line: whitespace collapsed, NUL replaced and cut to `max_chars`; `None` when nothing is left.
pub fn clean(text: &str, max_chars: usize) -> Option<String> {
    let mut text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    replace_nul(&mut text);
    truncate_chars(&mut text, max_chars);
    Some(text).filter(|text| !text.is_empty())
}

fn truncate_chars(text: &mut String, max_chars: usize) {
    if let Some((index, _)) = text.char_indices().nth(max_chars) {
        text.truncate(index);
    }
}
