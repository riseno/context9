//! AsciiDoc, as Antora and Asciidoctor write it, converted to Markdown in one pass over its
//! lines. Blocks do not nest; constructs it doesn't know degrade to text; nothing fails.

use crate::{
    MAX_MARKUP_BYTES, ParseOptions, ParsedDoc, bounded_lines, cap_indent, equals_heading, escape_fence, fence_for,
    fence_language, parse_markdown,
};

/// Lines the preprocessor acts on, in or out of code. Nothing is included or evaluated.
const PREPROCESSOR: [&str; 6] = [
    "include::",
    "include-code::",
    "ifdef::",
    "ifndef::",
    "ifeval::",
    "endif::",
];

/// Block macros whose lines are not prose.
const DROPPED: [&str; 4] = ["image::", "video::", "audio::", "toc::"];

/// Macros nested deeper than this are left as written.
const MAX_OPEN_BRACKETS: usize = 32;

/// The inline macros read as their text; any other `name:target[…]` stays as written.
const MACROS: [&str; 9] = [
    "link:",
    "xref:",
    "mailto:",
    "http://",
    "https://",
    "javadoc:",
    "configprop:",
    "footnote:",
    "image:",
];

/// A listing, literal, comment or passthrough block, read verbatim up to its closing line.
struct Verbatim {
    /// The closing line; empty for a `[source]` paragraph, which a blank line ends.
    end: String,
    language: String,
    text: String,
    /// False for comments and passthroughs.
    keep: bool,
}

impl Verbatim {
    fn new(end: &str, language: String, keep: bool) -> Self {
        Self {
            end: end.to_owned(),
            language,
            text: String::new(),
            keep,
        }
    }

    fn write(self, out: &mut String) {
        if self.keep && !self.text.trim().is_empty() {
            let fence = fence_for(&self.text);
            let language = fence_language(&self.language).unwrap_or_default();
            let code = self.text.trim_end();
            out.push_str(&format!("\n{fence}{language}\n{code}\n{fence}\n\n"));
        }
    }
}

pub fn parse_adoc(source: &str, options: &ParseOptions) -> ParsedDoc {
    // `.asc` also names PGP keys and signatures.
    if source.starts_with("-----BEGIN ") {
        return parse_markdown("", options);
    }
    let mut out = String::new();
    let mut block: Option<Verbatim> = None;
    // The language of a `[source]` attribute line, for the block it introduces.
    let mut language: Option<String> = None;
    let mut table = false;
    // A Markdown fence opens a block only when a later line closes it.
    let last_fence = bounded_lines(source)
        .enumerate()
        .filter(|(_, line)| line.trim_end() == "```")
        .map(|(at, _)| at)
        .last();
    for (at, line) in bounded_lines(source).enumerate() {
        let line = line.trim_end();
        let preprocessor = PREPROCESSOR.iter().any(|name| line.starts_with(name));
        if let Some(open) = &mut block {
            if line == open.end {
                if let Some(open) = block.take() {
                    open.write(&mut out);
                }
            } else if !preprocessor {
                open.text.push_str(line);
                open.text.push('\n');
            }
            continue;
        }
        if preprocessor || DROPPED.iter().any(|name| line.starts_with(name)) || is_attribute_entry(line) {
            continue;
        }
        if let Some(info) = line.strip_prefix("```").map(str::trim)
            && (info.is_empty() || fence_language(info).is_some())
            && last_fence.is_some_and(|last| last > at)
        {
            block = Some(Verbatim::new("```", info.to_owned(), true));
            continue;
        }
        match delimiter(line) {
            // `--` alone is an open block, code only after `[source]`.
            Some('-') if line != "--" || language.is_some() => {
                block = Some(Verbatim::new(line, language.take().unwrap_or_default(), true))
            }
            Some('.') => {
                language = None;
                block = Some(Verbatim::new(line, String::new(), true));
            }
            Some('/' | '+') => block = Some(Verbatim::new(line, String::new(), false)),
            // Example, sidebar, quote and open blocks: their content is read as it comes.
            Some(_) => {
                language = None;
                out.push('\n');
            }
            None if line.starts_with("|===") => {
                table = !table;
                out.push('\n');
            }
            None if line.starts_with("//") || line == "'''" || line == "<<<" => {}
            None if line.starts_with('[') && line.ends_with(']') => {
                language = source_language(line).or(language);
            }
            None if line.is_empty() || line == "+" => out.push('\n'),
            None => {
                if let Some((level, title)) = equals_heading(line) {
                    language = None;
                    out.push_str(&format!("\n{} {}\n\n", "#".repeat(level), inline(title)));
                } else if let Some(title) = block_title(line) {
                    out.push_str(&format!("\n{}\n\n", escape_fence(inline(title))));
                } else if let Some(language) = language.take() {
                    let mut paragraph = Verbatim::new("", language, true);
                    paragraph.text = format!("{line}\n");
                    block = Some(paragraph);
                } else if let Some(cell) = line.strip_prefix('|').filter(|_| table) {
                    out.push_str(&escape_fence(inline(cell.trim())));
                    out.push('\n');
                } else {
                    out.push_str(&escape_fence(cap_indent(&inline(&list_item(line)))));
                    out.push('\n');
                }
            }
        }
    }
    if let Some(open) = block {
        open.write(&mut out);
    }
    parse_markdown(&out, options)
}

/// The character of a block delimiter line: four or more of one, or the `--` of an open block.
fn delimiter(line: &str) -> Option<char> {
    let first = line.chars().next().filter(|c| "-./+=*_".contains(*c))?;
    let repeated = line.chars().all(|c| c == first);
    (repeated && (line.len() >= 4 || line == "--")).then_some(first)
}

/// `:name: value`, a document attribute.
fn is_attribute_entry(line: &str) -> bool {
    line.strip_prefix(':')
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(name, value)| {
            !name.is_empty() && !name.contains(' ') && (value.is_empty() || value.starts_with(' '))
        })
}

/// The language `[source,java]`, `[,java]` or Spring's `[configprops,yaml]` names, empty for a
/// bare `[source]`; `None` for any other attribute line.
fn source_language(line: &str) -> Option<String> {
    let mut parts = line.strip_prefix('[')?.strip_suffix(']')?.split(',').map(str::trim);
    let style = parts.next()?;
    let language = parts.next().filter(|part| !part.contains('='));
    let source = style == "source" || style.starts_with("source%") || style.starts_with("configprops");
    (source || (style.is_empty() && language.is_some())).then(|| language.unwrap_or_default().to_owned())
}

/// `.Title` above a block.
fn block_title(line: &str) -> Option<&str> {
    line.strip_prefix('.')
        .filter(|title| !title.starts_with(['.', ' ']) && !title.is_empty())
}

/// `** item` and `.. item` as Markdown list items, without their depth.
fn list_item(line: &str) -> String {
    let item = line.trim_start();
    for (marker, markdown) in [('*', "- "), ('.', "1. ")] {
        if item.starts_with(marker)
            && let Some(text) = item.trim_start_matches(marker).strip_prefix(' ')
        {
            return format!("{markdown}{text}");
        }
    }
    line.to_owned()
}

/// Links, cross references and the other [`MACROS`] as their text, inner ones first; code spans
/// stay as written.
fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // The open brackets: for a macro's, where it starts in `out`, its name and where its text starts.
    let mut open: Vec<Bracket> = Vec::new();
    let mut rest = text;
    // Cleared by the first `<<` with no `>>` after it, as no later one has one either.
    let mut references = true;
    while let Some(at) = rest.find(['`', '[', ']', '<']) {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let mut read = 1;
        if let Some(code) = tail.strip_prefix('`')
            && let Some(end) = code.find('`')
        {
            read = end + 2;
            out.push_str(&tail[..read]);
        } else if references && let Some(reference) = tail.strip_prefix("<<") {
            let Some(end) = reference.find(">>") else {
                references = false;
                out.push('<');
                rest = &tail[1..];
                continue;
            };
            let target = &reference[..end];
            out.push_str(target.split_once(',').map_or(target, |(_, label)| label.trim()));
            read = end + 4;
        } else if tail.starts_with('[') {
            let within = open.last().map_or(0, |bracket| bracket.label);
            let found = macro_before(&out, within).filter(|_| open.len() < MAX_OPEN_BRACKETS);
            // `String[]` inside a method's parentheses is an array type, not the macro's text.
            let array = tail.starts_with("[]")
                && found.is_some_and(|(start, _)| out[start..].contains('(') && !out[start..].contains(')'));
            if array {
                read = 2;
                out.push_str("[]");
            } else {
                out.push('[');
                open.push(Bracket {
                    found,
                    label: out.len(),
                });
            }
        } else if tail.starts_with(']')
            && let Some(Bracket {
                found: Some((start, name)),
                label,
            }) = open.pop()
        {
            let rendered = render(name, &out[start + name.len()..label - 1], &out[label..]);
            out.truncate(start);
            out.push_str(&rendered);
        } else {
            out.push_str(&tail[..1]);
        }
        rest = &tail[read..];
    }
    out.push_str(rest);
    out
}

/// An open `[`: the macro it belongs to, as where that starts and its name, and where its text
/// starts.
struct Bracket {
    found: Option<(usize, &'static str)>,
    label: usize,
}

/// The macro ending `text`, no earlier than `from`, as where it starts and its name.
fn macro_before(text: &str, from: usize) -> Option<(usize, &'static str)> {
    let from = from.max(text.floor_char_boundary(text.len().saturating_sub(MAX_MARKUP_BYTES)));
    let last = text[from..].rsplit(char::is_whitespace).next().unwrap_or_default();
    let word = text.len() - last.len();
    MACROS
        .iter()
        .filter_map(|name| Some((word + text[word..].find(name)?, *name)))
        .min_by_key(|(start, _)| *start)
}

fn render(name: &str, target: &str, label: &str) -> String {
    let label = label.trim().trim_end_matches('^');
    // A URL's scheme is part of the target it shows when it has no text.
    let shown = || match name.ends_with("//") {
        true => format!("{name}{target}"),
        false => target.to_owned(),
    };
    match name {
        "javadoc:" if label.is_empty() || label.contains('=') => {
            let at = if label.contains("annotation") { "@" } else { "" };
            format!("`{at}{}`", class_name(target))
        }
        "javadoc:" => format!("`{label}`"),
        "configprop:" => format!("`{target}`"),
        "footnote:" => format!(" ({label})"),
        "image:" => label.to_owned(),
        _ if label.is_empty() => shown(),
        _ => label.to_owned(),
    }
}

/// `org.example.Type#method(java.lang.String)` as `Type#method`.
fn class_name(target: &str) -> &str {
    let name = target.split('(').next().unwrap_or(target);
    let start = name
        .split_inclusive('.')
        .take_while(|part| part.starts_with(|c: char| c.is_ascii_lowercase()) && part.ends_with('.'))
        .map(str::len)
        .sum();
    &name[start..]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Snippet, SnippetKind};

    fn parse(source: &str) -> ParsedDoc {
        parse_adoc(source, &ParseOptions::default())
    }

    fn code(doc: &ParsedDoc) -> Vec<&Snippet> {
        doc.snippets
            .iter()
            .filter(|snippet| snippet.kind == SnippetKind::Code)
            .collect()
    }

    fn prose(doc: &ParsedDoc) -> String {
        let info = doc.snippets.iter().filter(|snippet| snippet.kind == SnippetKind::Info);
        info.map(|snippet| snippet.content.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn headings_code_and_literal_blocks() {
        let doc = parse(
            "= Title\n\n== Section\n\nRun it:\n\n[source,java]\n----\nclass A {}\n----\n\n\
             === Sub\n\n....\nPort 8080 was in use.\n....\n\n[source]\nmvn test\n\n[,yaml]\n----\na: 1\n----\n",
        );
        assert_eq!(doc.title.as_deref(), Some("Title"));
        let found: Vec<_> = code(&doc)
            .iter()
            .map(|s| (s.title.as_str(), s.language.as_deref(), s.content.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("Section", Some("java"), "class A {}"),
                ("Sub", None, "Port 8080 was in use."),
                ("Sub", None, "mvn test"),
                ("Sub", Some("yaml"), "a: 1"),
            ]
        );
        assert_eq!(code(&doc)[0].description, "Run it:");
    }

    #[test]
    fn directives_and_attributes_are_dropped_and_references_become_text() {
        let doc = parse(
            "= T\n:toc: left\ninclude::x.adoc[]\nifdef::env[]\n// a comment\n\n\
             NOTE: See link:https://a.test/x[the site], xref:b.adoc#c[the page] and <<anchor,below>>.\n\
             Call javadoc:org.example.Spring#run(java.lang.String)[] with configprop:a.b[] and \
             javadoc:org.example.Boot[format=annotation] at https://a.test/y[home]; `x[0]` stays.\n\
             See xref:c.adoc[the javadoc:org.example.Foo[] type] and javadoc:org.example.A#b(java.lang.String[])[], or javadoc:org.example.C[], too.\n\
             endif::[]\n\n////\nhidden words that are never shown to anyone\n////\n\
             ----\ninclude::Main.java[]\n----\n",
        );
        assert!(code(&doc).is_empty());
        assert_eq!(
            prose(&doc),
            "NOTE: See the site, the page and below.\n\
             Call `Spring#run` with `a.b` and `@Boot` at home; `x[0]` stays.\n\
             See the `Foo` type and `A#b`, or `C`, too."
        );
    }

    #[test]
    fn a_file_of_includes_yields_nothing() {
        assert!(parse("include::a.adoc[]\n\ninclude::b.adoc[]\n").snippets.is_empty());
        assert!(
            parse("-----BEGIN PGP SIGNATURE-----\nabc\n-----END PGP SIGNATURE-----\n")
                .snippets
                .is_empty()
        );
    }

    #[test]
    fn an_overlong_line_ends_the_file() {
        let doc = parse(&format!(
            "----\nkept\n----\n{}\n----\nlost\n----\n",
            "a".repeat(100_001)
        ));
        assert_eq!(code(&doc).iter().map(|s| &s.content).collect::<Vec<_>>(), ["kept"]);
    }

    /// From spring-boot's `features/spring-application.adoc` (Apache-2.0).
    #[test]
    fn spring_boot_page() {
        let doc = parse(include_str!("../tests/fixtures/spring-boot.adoc"));
        assert_eq!(doc.title.as_deref(), Some("SpringApplication"));
        let languages: Vec<_> = code(&doc).iter().map(|s| s.language.as_deref()).collect();
        assert_eq!(languages, [None, Some("shell")]);
        assert!(prose(&doc).contains("The `SpringApplication` class provides"));
        assert!(!prose(&doc).contains("include"));
    }

    #[test]
    fn multi_byte_whitespace_before_a_bracket() {
        let doc = parse("See\u{a0}[1] and\u{3000}[2] in the notes, or\u{3000}xref:a.adoc[the page] for all of them.\n");
        assert_eq!(
            prose(&doc),
            "See\u{a0}[1] and\u{3000}[2] in the notes, or\u{3000}the page for all of them."
        );
    }

    #[test]
    fn hostile_lines_parse_in_linear_time() {
        for unit in ["a[]", "link:(x[]", "<<", "link:a[x", "é["] {
            let line = unit.repeat(100_000 / unit.chars().count());
            let started = std::time::Instant::now();
            inline(&line);
            assert!(started.elapsed().as_secs() < 5, "{unit}: {:?}", started.elapsed());
        }
    }

    #[test]
    fn a_fence_in_prose_opens_no_code_block() {
        let doc = parse(
            "```not a block``` starts this paragraph of plain prose.\n\n~~~\n\n* ```\n\n\
             The text after them is still prose, not code.\n",
        );
        assert!(code(&doc).is_empty(), "{:?}", code(&doc));
        assert!(prose(&doc).contains("still prose"));
    }

    #[test]
    fn an_open_block_is_code_only_after_a_source_attribute() {
        let doc = parse(
            "[source,java]\n--\nclass A {}\n--\n\n--\nAn open block of ordinary prose, long enough to be kept.\n--\n",
        );
        let found: Vec<_> = code(&doc)
            .iter()
            .map(|s| (s.language.as_deref(), s.content.as_str()))
            .collect();
        assert_eq!(found, [(Some("java"), "class A {}")]);
        assert_eq!(prose(&doc), "An open block of ordinary prose, long enough to be kept.");
    }

    #[test]
    fn a_closed_markdown_fence_is_code() {
        let doc = parse("```java\nclass A {}\n```\n\n```\nplain\n```\n");
        let found: Vec<_> = code(&doc)
            .iter()
            .map(|s| (s.language.as_deref(), s.content.as_str()))
            .collect();
        assert_eq!(found, [(Some("java"), "class A {}"), (None, "plain")]);
    }

    #[test]
    fn an_unmatched_fence_and_tildes_stay_text() {
        for source in [
            "```java\n\nThe text after an unmatched fence is still prose.\n",
            "~~~\n\nThe text between tildes is still prose, not code.\n\n~~~\n",
        ] {
            let doc = parse(source);
            assert!(code(&doc).is_empty(), "{:?}", code(&doc));
            assert!(prose(&doc).contains("still prose"));
        }
    }
}
