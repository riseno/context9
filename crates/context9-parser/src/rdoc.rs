//! RDoc markup, as Ruby projects write `.rdoc` files, converted to Markdown in one pass over its
//! lines. Lists do not nest; constructs it doesn't know degrade to text; nothing fails.

use crate::rst::{dedent, indent_width};
use crate::{
    MAX_MARKUP_BYTES, ParseOptions, ParsedDoc, bounded_lines, cap_indent, equals_heading, escape_fence, fence_for,
    parse_markdown,
};

pub fn parse_rdoc(source: &str, options: &ParseOptions) -> ParsedDoc {
    let mut out = String::new();
    // A verbatim block: its first line's indentation, and its text.
    let mut code: Option<(usize, String)> = None;
    // The column text is at: deeper after a blank line is code. `None` after a list label, whose
    // body sets it.
    let mut margin = Some(0);
    let mut blank = true;
    // Between `--` and `++` RDoc documents nothing.
    let mut hidden = false;
    for line in bounded_lines(source) {
        let text = line.trim();
        let indent = indent_width(line);
        if text.is_empty() {
            match &mut code {
                Some((_, code)) => code.push('\n'),
                None => out.push('\n'),
            }
            blank = true;
            continue;
        }
        if let Some((first, body)) = &mut code {
            if indent > margin.unwrap_or(indent) {
                body.push_str(&dedent(line, *first));
                body.push('\n');
                continue;
            }
            write_code(&mut out, body);
            code = None;
        }
        if hidden || text == "--" {
            hidden = text != "++";
            continue;
        }
        let at = *margin.get_or_insert(indent);
        let item = list_item(text);
        if item.is_none() && blank && indent > at {
            code = Some((indent, format!("{}\n", dedent(line, indent))));
            continue;
        }
        blank = false;
        if let Some((level, title)) = equals_heading(text) {
            out.push_str(&format!("\n{} {}\n\n", "#".repeat(level), inline(title)));
            (margin, blank) = (Some(0), true);
        } else if let Some((item, column)) = item {
            out.push_str(&escape_fence(cap_indent(&inline(&item))));
            out.push('\n');
            margin = column.map(|column| indent + column);
        } else if !is_dropped(text) {
            margin = Some(at.min(indent));
            // A `#` here is text, such as a method's name, not a Markdown heading.
            let escape = if text.starts_with('#') { "\\" } else { "" };
            out.push_str(&format!("{escape}{}\n", escape_fence(inline(text))));
        }
    }
    if let Some((_, body)) = code {
        write_code(&mut out, &body);
    }
    parse_markdown(&out, options)
}

fn write_code(out: &mut String, code: &str) {
    let code = code.trim_end();
    let fence = fence_for(code);
    out.push_str(&format!("{fence}\n{code}\n{fence}\n\n"));
}

/// A rule, or a directive such as `:include:` or `:nodoc:`.
fn is_dropped(text: &str) -> bool {
    let rule = text.len() >= 3 && text.bytes().all(|b| b == b'-');
    let directive = text
        .strip_prefix(':')
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'));
    rule || directive
}

/// A bullet, numbered or labelled list item as Markdown, and the column its text continues at
/// (`None` for a labelled item, whose body chooses it).
fn list_item(text: &str) -> Option<(String, Option<usize>)> {
    if let Some(item) = text.strip_prefix("* ").or_else(|| text.strip_prefix("- ")) {
        return Some((format!("- {}", item.trim_start()), Some(2)));
    }
    if let Some((number, item)) = text.split_once(". ")
        && (1..=3).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
    {
        return Some((format!("{number}. {item}"), Some(number.len() + 2)));
    }
    if let Some((label, rest)) = text.strip_prefix('[').and_then(|text| text.split_once(']'))
        && (rest.is_empty() || rest.starts_with(' '))
    {
        return Some((format!("- {label} {}", rest.trim()), None));
    }
    let (label, rest) = text.split_once("::")?;
    (!label.is_empty() && (rest.is_empty() || rest.starts_with(' ')))
        .then(|| (format!("- {}: {}", label.trim_end(), rest.trim()), None))
}

/// `<tt>`, `<code>`, `<em>`, `<b>`, `<i>` and `+word+` as their text, and `{text}[url]` and
/// `word[url]` as the text.
fn inline(text: &str) -> String {
    let mut text = text.to_owned();
    for tag in ["tt", "code", "em", "b", "i"] {
        text = text.replace(&format!("<{tag}>"), "").replace(&format!("</{tag}>"), "");
    }
    let words: Vec<String> = text.split(' ').map(plus_word).collect();
    without_targets(&words.join(" "))
}

/// `+word+`, with the punctuation around it, as `word`.
fn plus_word(word: &str) -> String {
    let core = word.trim_matches(|c: char| c != '+' && c.is_ascii_punctuation());
    match core.strip_prefix('+').and_then(|core| core.strip_suffix('+')) {
        Some(inner) if !inner.is_empty() && !inner.contains('+') => word.replacen(core, inner, 1),
        _ => word.to_owned(),
    }
}

fn without_targets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('[') {
        let (head, tail) = rest.split_at(at);
        out.push_str(head);
        let near = &tail[..tail.floor_char_boundary(MAX_MARKUP_BYTES)];
        let target = near.find(']').map(|end| (&tail[1..end], &tail[end + 1..]));
        if let Some((target, after)) = target
            && ["http://", "https://", "rdoc-ref:", "link:"]
                .iter()
                .any(|scheme| target.starts_with(scheme))
        {
            let near = out.floor_char_boundary(out.len().saturating_sub(MAX_MARKUP_BYTES));
            if out.ends_with('}')
                && let Some(open) = out[near..].rfind('{').map(|at| near + at)
            {
                out.pop();
                out.remove(open);
            }
            rest = after;
        } else {
            out.push('[');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SnippetKind;

    fn parse(source: &str) -> ParsedDoc {
        parse_rdoc(source, &ParseOptions::default())
    }

    fn of(doc: &ParsedDoc, kind: SnippetKind) -> Vec<(&str, &str)> {
        let found = doc.snippets.iter().filter(|snippet| snippet.kind == kind);
        found.map(|s| (s.title.as_str(), s.content.as_str())).collect()
    }

    #[test]
    fn headings_and_indented_code() {
        let doc = parse(
            "= Title\n\n== Section\n\nDeclare a task with +task+ or <tt>rule</tt>:\n\n  task :a do\n\n    b\n  end\n\n\
             * A list item that goes on\n  to a second line.\n\n  And a second paragraph of it.\n\n\
             [<tt>--all</tt> (-A)]\n\n    Shows {every task}[https://a.test] there is.\n",
        );
        assert_eq!(doc.title.as_deref(), Some("Title"));
        assert_eq!(of(&doc, SnippetKind::Code), [("Section", "task :a do\n\n  b\nend")]);
        let prose = of(&doc, SnippetKind::Info)[0].1;
        assert!(prose.starts_with("Declare a task with task or rule:"), "{prose}");
        assert!(prose.contains("And a second paragraph of it."), "{prose}");
        assert!(
            prose.contains("- --all (-A)") && prose.contains("Shows every task there is."),
            "{prose}"
        );
    }

    /// From rake's `README.rdoc` (MIT).
    #[test]
    fn rake_readme() {
        let doc = parse(include_str!("../tests/fixtures/rake.rdoc"));
        assert_eq!(doc.title.as_deref(), Some("RAKE -- Ruby Make"));
        let code = of(&doc, SnippetKind::Code);
        assert_eq!(
            code,
            [
                ("Gem Installation", "gem install rake"),
                (
                    "Simple Example",
                    "task default: %w[test]\n\ntask :test do\n  ruby \"test/unittest.rb\"\nend"
                ),
            ]
        );
    }

    #[test]
    fn a_fence_in_prose_opens_no_code_block() {
        let doc = parse("~~~\n\n```ruby\n\n* ~~~\n\nThe text after them is still prose, not code.\n");
        assert!(of(&doc, SnippetKind::Code).is_empty());
        assert!(of(&doc, SnippetKind::Info)[0].1.contains("still prose"));
    }

    #[test]
    fn hostile_lines_parse_in_linear_time() {
        for unit in ["[", "a}[http://x]", "é["] {
            let line = unit.repeat(100_000 / unit.chars().count());
            let started = std::time::Instant::now();
            inline(&line);
            assert!(started.elapsed().as_secs() < 5, "{unit}: {:?}", started.elapsed());
        }
    }
}
