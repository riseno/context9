//! reStructuredText, as Sphinx writes it, converted to Markdown in one forward pass over its
//! lines. Constructs it doesn't know degrade to text; nothing fails.

use crate::{ParseOptions, ParsedDoc, cap_indent, fence_for, fence_language, parse_markdown};

/// Directive bodies nested deeper than this are read as text.
const MAX_DEPTH: usize = 32;

/// Sphinx build directives whose bodies are not documentation.
const DROPPED: [&str; 13] = [
    "toctree",
    "image",
    "figure",
    "only",
    "contents",
    "index",
    "raw",
    "include",
    "highlight",
    "currentmodule",
    "module",
    "meta",
    "ifconfig",
];

/// Roles whose text reads as prose; every other role renders as inline code.
const PROSE_ROLES: [&str; 12] = [
    "ref",
    "doc",
    "term",
    "numref",
    "download",
    "any",
    "abbr",
    "guilabel",
    "menuselection",
    "emphasis",
    "strong",
    "title-reference",
];

pub fn parse_rst(source: &str, options: &ParseOptions) -> ParsedDoc {
    let mut converter = Converter::default();
    for line in source.lines() {
        converter.line(line);
    }
    parse_markdown(&converter.finish(), options)
}

enum Body {
    /// A code directive or a literal block: the language and the code so far.
    Code(Option<String>, String),
    /// An admonition, with its label until the first line of its body takes it.
    Quote(Option<String>),
    /// An unknown directive, whose body is kept.
    Text,
    Drop,
}

/// An open directive or literal block.
struct Block {
    /// The indentation of the line that opened it; its body is indented further.
    parent: usize,
    /// The body's indentation, set by its first line.
    indent: Option<usize>,
    body: Body,
    /// Whether the body has begun, after any `:option:` lines.
    started: bool,
}

#[derive(Default)]
struct Converter {
    out: String,
    blocks: Vec<Block>,
    /// Section styles, (character, overlined), in order of first appearance.
    styles: Vec<(char, bool)>,
    /// The last top-level text line, held back in case an underline follows it.
    pending: Option<String>,
    /// A top-level overline that may start a section title.
    overline: Option<char>,
    /// The indentation of a paragraph that ended in `::`, whose next deeper block is literal.
    literal_after: Option<usize>,
}

impl Converter {
    fn line(&mut self, raw: &str) {
        let text = raw.trim();
        let indent = indent_width(raw);
        if text.is_empty() {
            self.flush_pending();
            self.overline = None;
            match self.blocks.last_mut() {
                Some(Block {
                    body: Body::Code(_, code),
                    indent: Some(_),
                    ..
                }) => code.push('\n'),
                Some(Block { body: Body::Drop, .. }) => {}
                _ => self.emit(""),
            }
            return;
        }

        while let Some(block) = self.blocks.last() {
            if indent >= block.indent.unwrap_or(block.parent + 1) {
                break;
            }
            self.close_block();
        }
        if let Some(block) = self.blocks.last_mut() {
            block.indent.get_or_insert(indent);
        }
        if let Some(parent) = self.literal_after.take()
            && indent > parent
            && self.blocks.len() < MAX_DEPTH
        {
            self.flush_pending();
            self.take_label();
            self.blocks.push(Block {
                parent,
                indent: Some(indent),
                body: Body::Code(None, String::new()),
                started: true,
            });
        }

        let base = self.blocks.last().and_then(|block| block.indent).unwrap_or(0);
        if let Some(block) = self.blocks.last_mut() {
            if !block.started && is_option(text) {
                return;
            }
            block.started = true;
            match &mut block.body {
                Body::Drop => return,
                Body::Code(_, code) => {
                    code.push_str(&dedent(raw, base));
                    code.push('\n');
                    return;
                }
                Body::Quote(_) | Body::Text => {}
            }
        }

        if (text == ".." || text.starts_with(".. ")) && self.blocks.len() < MAX_DEPTH {
            self.flush_pending();
            self.directive(text, indent);
            return;
        }
        if self.blocks.is_empty() && (indent == 0 || self.overline.is_some()) && self.section_adornment(text) {
            return;
        }

        self.flush_pending();
        let mut line = text.to_owned();
        if let Some(before) = text.strip_suffix("::") {
            self.literal_after = Some(indent);
            line = match before.strip_suffix(' ') {
                Some(before) => before.trim_end().to_owned(),
                None if before.is_empty() => String::new(),
                None => format!("{before}:"),
            };
            if line.is_empty() {
                return;
            }
        }
        if let Some(item) = line.strip_prefix("#. ") {
            line = format!("1. {item}");
        }
        if self.blocks.is_empty() && indent == 0 {
            self.pending = Some(line);
        } else {
            let relative = " ".repeat(indent - base);
            self.emit(&cap_indent(&format!("{relative}{}", inline(&line))));
        }
    }

    /// Handles a line of one repeated punctuation character at the top level: an overline, the
    /// underline of the held-back line, or a transition. False when the line is not one.
    fn section_adornment(&mut self, text: &str) -> bool {
        let Some(marker) = adornment(text) else {
            if self.overline.is_some() && self.pending.is_some() {
                self.overline = None;
            } else if self.overline.is_some() {
                // The line after an overline is the title, wherever its text starts.
                self.pending = Some(text.to_owned());
                return true;
            }
            return false;
        };
        match self.pending.take() {
            Some(title) if text.chars().count() >= title.chars().count() => {
                let style = (marker, self.overline.take() == Some(marker));
                let level = match self.styles.iter().position(|known| *known == style) {
                    Some(index) => index + 1,
                    None => {
                        self.styles.push(style);
                        self.styles.len()
                    }
                };
                self.emit(&format!("{} {}", "#".repeat(level.min(6)), inline(&title)));
                self.emit("");
            }
            Some(title) => {
                self.overline = None;
                self.pending = Some(title);
                self.flush_pending();
                self.emit("");
            }
            None => self.overline = Some(marker),
        }
        true
    }

    fn directive(&mut self, text: &str, indent: usize) {
        let rest = text.trim_start_matches('.').trim_start();
        let named = rest.split_once("::").filter(|(name, _)| {
            !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':' | '+' | '.'))
        });
        let body = match named {
            None => Body::Drop,
            Some((name, args)) => {
                let name = name.to_ascii_lowercase();
                let args = args.trim();
                match name.as_str() {
                    "code-block" | "sourcecode" | "code" => Body::Code(
                        args.split_whitespace()
                            .next()
                            .and_then(fence_language)
                            .map(str::to_owned),
                        String::new(),
                    ),
                    "literalinclude" => {
                        self.take_label();
                        self.emit(&format!("(see `{args}`)"));
                        self.emit("");
                        Body::Drop
                    }
                    name if DROPPED.contains(&name) || name.starts_with("auto") => Body::Drop,
                    name => match admonition(name, args) {
                        Some((label, None)) => Body::Quote(Some(label)),
                        Some((label, Some(text))) => {
                            self.take_label();
                            self.blocks.push(Block {
                                parent: indent,
                                indent: None,
                                body: Body::Quote(None),
                                started: false,
                            });
                            self.emit(&format!("{label} {}", inline(text)));
                            return;
                        }
                        None => {
                            if !args.is_empty() {
                                self.take_label();
                                self.emit(&inline(args));
                            }
                            Body::Text
                        }
                    },
                }
            }
        };
        if matches!(body, Body::Code(..)) {
            self.take_label();
        }
        self.blocks.push(Block {
            parent: indent,
            indent: None,
            body,
            started: false,
        });
    }

    fn close_block(&mut self) {
        self.take_label();
        let Some(block) = self.blocks.pop() else {
            return;
        };
        match block.body {
            Body::Code(language, code) => {
                let code = code.trim_end().trim_start_matches('\n');
                if !code.is_empty() {
                    let fence = fence_for(code);
                    self.emit(&format!("{fence}{}", language.unwrap_or_default()));
                    for line in code.lines() {
                        self.emit(line);
                    }
                    self.emit(&fence);
                }
                self.emit("");
            }
            // Ends the quote, so a following paragraph isn't read as its continuation.
            Body::Quote(_) => self.out.push('\n'),
            Body::Text | Body::Drop => {}
        }
    }

    /// Writes a line, quoted once for each open admonition. The innermost admonition's label
    /// starts its first line.
    fn emit(&mut self, line: &str) {
        let quotes = self
            .blocks
            .iter()
            .filter(|block| matches!(block.body, Body::Quote(_)))
            .count();
        let label = match self.blocks.last_mut() {
            Some(Block {
                body: Body::Quote(label),
                ..
            }) if !line.is_empty() => label.take(),
            _ => None,
        };
        self.out.push_str(&"> ".repeat(quotes));
        if let Some(label) = label {
            self.out.push_str(&label);
            self.out.push(' ');
        }
        self.out.push_str(line);
        self.out.push('\n');
    }

    /// Writes the innermost admonition's label on a line of its own, before a block it holds.
    fn take_label(&mut self) {
        if let Some(Block {
            body: Body::Quote(label @ Some(_)),
            ..
        }) = self.blocks.last_mut()
        {
            let label = label.take().unwrap_or_default();
            self.emit(&label);
        }
    }

    fn flush_pending(&mut self) {
        if let Some(line) = self.pending.take() {
            self.emit(&inline(&line));
        }
    }

    fn finish(mut self) -> String {
        self.flush_pending();
        while !self.blocks.is_empty() {
            self.close_block();
        }
        self.out
    }
}

/// The label of an admonition directive and the text its arguments start its body with.
fn admonition<'a>(name: &str, args: &'a str) -> Option<(String, Option<&'a str>)> {
    let text = Some(args).filter(|args| !args.is_empty());
    let versioned = |verb: &str| {
        let (version, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
        let rest = Some(rest.trim()).filter(|rest| !rest.is_empty());
        Some((format!("**{verb} {version}:**"), rest))
    };
    let label = match name {
        "versionadded" => return versioned("Added in"),
        "versionchanged" => return versioned("Changed in"),
        "deprecated" => return versioned("Deprecated since"),
        "note" => "Note",
        "warning" => "Warning",
        "tip" => "Tip",
        "important" => "Important",
        "caution" => "Caution",
        "danger" => "Danger",
        "attention" => "Attention",
        "hint" => "Hint",
        "error" => "Error",
        "seealso" => "See also",
        _ => return None,
    };
    Some((format!("**{label}:**"), text))
}

/// The character a section adornment line repeats.
fn adornment(text: &str) -> Option<char> {
    let first = text.chars().next().filter(char::is_ascii_punctuation)?;
    (text.len() >= 2 && text != "::" && text.chars().all(|c| c == first)).then_some(first)
}

fn is_option(text: &str) -> bool {
    text.starts_with(':')
        && text[1..]
            .split_once(':')
            .is_some_and(|(name, _)| !name.is_empty() && !name.contains(char::is_whitespace) && !name.contains('`'))
}

/// Tabs advance to the next multiple of eight, as in docutils.
pub(crate) fn indent_width(line: &str) -> usize {
    let mut width = 0;
    for c in line.chars() {
        match c {
            ' ' => width += 1,
            '\t' => width = (width / 8 + 1) * 8,
            _ => break,
        }
    }
    width
}

pub(crate) fn dedent(line: &str, columns: usize) -> String {
    let content = line.trim_start_matches([' ', '\t']);
    format!("{}{content}", " ".repeat(indent_width(line).saturating_sub(columns)))
}

/// Roles, inline literals and hyperlink references as Markdown.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(['`', ':']) {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some(literal) = rest.strip_prefix("``")
            && let Some(end) = literal.find("``")
        {
            out.push_str(&code_span(&literal[..end]));
            rest = &literal[end + 2..];
        } else if let Some((role, content, len)) = role_at(rest) {
            out.push_str(&render_role(role, content));
            rest = &rest[len..];
        } else if let Some(reference) = rest.strip_prefix('`')
            && let Some(end) = reference.find('`')
        {
            let after = &reference[end + 1..];
            let underscores = (after.len() - after.trim_start_matches('_').len()).min(2);
            match underscores {
                0 => out.push_str(&rest[..end + 2]),
                _ => out.push_str(&link(&reference[..end])),
            }
            rest = &after[underscores..];
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// `:name:`content`` at the start of `text`: the role name, its content and the length.
fn role_at(text: &str) -> Option<(&str, &str, usize)> {
    // Only as far as the longest name, or a line of `a:a:…` scans its rest at every `:`.
    let name_len = text
        .bytes()
        .skip(1)
        .take(40)
        .position(|c| !(c.is_ascii_alphanumeric() || matches!(c, b':' | b'-' | b'_' | b'.' | b'+')))?
        + 1;
    if !(3..=40).contains(&name_len) || !text[..name_len].ends_with(':') || !text[name_len..].starts_with('`') {
        return None;
    }
    let name = &text[1..name_len - 1];
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let content_start = name_len + 1;
    let end = text[content_start..].find('`')?;
    Some((name, &text[content_start..content_start + end], content_start + end + 1))
}

fn render_role(role: &str, content: &str) -> String {
    let role = role.rsplit(':').next().unwrap_or(role).to_ascii_lowercase();
    let label = match content.strip_suffix('>').and_then(|target| target.rsplit_once('<')) {
        Some((label, _)) if !label.trim().is_empty() => label.trim().to_owned(),
        Some((_, target)) => target.to_owned(),
        None => {
            let content = content.trim_start_matches('!');
            match content.strip_prefix('~') {
                Some(path) => path.rsplit('.').next().unwrap_or(path).to_owned(),
                None => content.to_owned(),
            }
        }
    };
    if PROSE_ROLES.contains(&role.as_str()) {
        label
    } else {
        code_span(&label)
    }
}

fn code_span(code: &str) -> String {
    if code.contains('`') {
        format!("`` {code} ``")
    } else {
        format!("`{code}`")
    }
}

/// `text <url>` as a Markdown link; a bare reference name as its text.
fn link(reference: &str) -> String {
    match reference.strip_suffix('>').and_then(|target| target.rsplit_once('<')) {
        Some((text, url)) if !text.trim().is_empty() => format!("[{}]({url})", text.trim()),
        Some((_, url)) => url.to_owned(),
        None => reference.to_owned(),
    }
}
