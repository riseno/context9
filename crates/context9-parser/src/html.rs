//! HTML pages: the main content, without site chrome, converted to Markdown.

use htmd::HtmlToMarkdown;
use htmd::element_handler::{Element, Handlers};
use htmd::node::{Node, Tree};
use htmd::options::{NestingDepthLimit, Options};

use crate::{
    MAX_DESCRIPTION_CHARS, MAX_LINKS, MAX_TITLE_CHARS, ParseOptions, ParsedDoc, cap_snippets, clean, parse_markdown,
};

/// Pages whose elements nest deeper than this are skipped, by a scan before the parser sees them
/// and, for what the scan can't tell, before the recursive conversion to Markdown.
const MAX_DEPTH: usize = 256;

/// Elements that are never documentation.
const CHROME: [&str; 10] = [
    "nav", "footer", "aside", "form", "script", "style", "noscript", "svg", "iframe", "button",
];
/// A `class` or `id` holding one of these marks site chrome (a heuristic).
const CHROME_MARKERS: [&str; 7] = [
    "sidebar",
    "breadcrumb",
    "cookie",
    "menu",
    "toolbar",
    "pagination",
    "edit-page",
];
/// The containers the class and id heuristic looks at.
const CONTAINERS: [&str; 12] = [
    "div", "section", "ul", "ol", "li", "span", "p", "a", "table", "details", "dl", "small",
];

pub struct HtmlMeta {
    /// `<title>`, else the first `<h1>`, at most 200 characters.
    pub title: Option<String>,
    /// `<meta name="description">`, at most 500 characters.
    pub description: Option<String>,
}

/// The content root (`main`, `article`, `[role=main]`, else `body`) as snippets; the page's
/// title stands in when the content has no heading.
pub fn parse_html(source: &str, options: &ParseOptions) -> ParsedDoc {
    let empty = ParsedDoc {
        title: None,
        snippets: Vec::new(),
    };
    let Some(tree) = parse_tree(source) else {
        return empty;
    };
    let document = tree.root();
    let main = document.find(|node| {
        matches!(node.tag_name(), Some("main" | "article")) || node.attr("role").is_some_and(|role| &*role == "main")
    });
    // A page's own header (its title, often) lives inside `main`; outside it, a header is the site's.
    let (root, chrome) = match main {
        Some(main) => (main, CHROME.to_vec()),
        None => match document.find(|node| node.tag_name() == Some("body")) {
            Some(body) => (body, [CHROME.as_slice(), &["header"]].concat()),
            None => return empty,
        },
    };
    let converter = HtmlToMarkdown::builder()
        .options(Options {
            nesting_depth_limit: NestingDepthLimit::Error(MAX_DEPTH),
            ..Options::default()
        })
        .skip_tags(chrome)
        .add_handler(CONTAINERS.to_vec(), |handlers: &dyn Handlers, element: &Element| {
            if is_chrome(element.node) {
                None
            } else {
                handlers.fallback(element)
            }
        })
        .build();
    let Ok(markdown) = converter.convert(&root) else {
        return empty;
    };

    let mut doc = parse_markdown(&markdown, options);
    if doc.title.is_none() {
        doc.title = meta(&document).title;
        if let Some(title) = &doc.title {
            for snippet in doc.snippets.iter_mut().filter(|snippet| snippet.title.is_empty()) {
                snippet.title.clone_from(title);
            }
        }
    }
    cap_snippets(doc)
}

/// The raw `href` of every `a` element, in document order, at most 5000.
pub fn html_links(source: &str) -> Vec<String> {
    let mut links = Vec::new();
    if let Some(tree) = parse_tree(source) {
        tree.root().find(|node| {
            if node.tag_name() == Some("a")
                && let Some(href) = node.attr("href")
            {
                links.push(href.trim().to_owned());
            }
            links.len() >= MAX_LINKS
        });
    }
    links
}

pub fn html_meta(source: &str) -> HtmlMeta {
    match parse_tree(source) {
        Some(tree) => meta(&tree.root()),
        None => HtmlMeta {
            title: None,
            description: None,
        },
    }
}

fn meta(document: &Node<'_>) -> HtmlMeta {
    let text_of = |tag: &str| {
        let element = document.find(|node| node.tag_name() == Some(tag))?;
        let mut text = String::new();
        element.find(|node| {
            if let Some(part) = node.text() {
                text.push_str(&part);
            }
            false
        });
        Some(text)
    };
    let description = document
        .find(|node| {
            node.tag_name() == Some("meta")
                && node
                    .attr("name")
                    .is_some_and(|name| name.eq_ignore_ascii_case("description"))
        })
        .and_then(|node| node.attr("content").map(|content| content.to_string()));
    HtmlMeta {
        title: [text_of("title"), text_of("h1")]
            .into_iter()
            .flatten()
            .find_map(|title| clean(&title, MAX_TITLE_CHARS)),
        description: description.and_then(|description| clean(&description, MAX_DESCRIPTION_CHARS)),
    }
}

fn is_chrome(node: &Node<'_>) -> bool {
    if node.attr("aria-hidden").is_some_and(|hidden| &*hidden == "true") {
        return true;
    }
    ["class", "id"].into_iter().any(|name| {
        node.attr(name).is_some_and(|value| {
            let value = value.to_ascii_lowercase();
            CHROME_MARKERS.iter().any(|marker| value.contains(marker))
        })
    })
}

fn parse_tree(source: &str) -> Option<Tree> {
    if nests_deeper_than(source, MAX_DEPTH) {
        return None;
    }
    HtmlToMarkdown::new().html_to_tree(source).ok()
}

/// Elements that never hold children, and those whose end tag the parser implies.
const NO_DEPTH: [&str; 33] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr", "p",
    "li", "dt", "dd", "tr", "td", "th", "option", "optgroup", "thead", "tbody", "tfoot", "colgroup", "caption", "rt",
    "rp", "html", "head", "body",
];
/// Elements whose content is text, so a `<` inside them is no tag.
const RAW_TEXT: [&str; 5] = ["script", "style", "textarea", "title", "xmp"];

/// A cheap scan of the tags, closing an open element as the parser would on its end tag.
/// Parsers spend time in the depth of open elements per tag, so a hostile page nested
/// 100,000 deep is refused here, before parsing. It errs deep: a `/>` opens the element, as the
/// parser reads it outside `svg` and `math`, and inside those raw text tags hold markup.
// ponytail: an inline SVG of more than 256 self-closed elements refuses its page; track foreign
// content as the parser does (breakouts and integration points) if real docs hit that.
fn nests_deeper_than(source: &str, limit: usize) -> bool {
    let lower = source.to_ascii_lowercase();
    let mut open: Vec<&str> = Vec::new();
    let mut at = 0;
    while let Some(offset) = lower[at..].find('<') {
        let tag = &lower[at + offset..];
        at += offset + 1;
        if let Some(comment) = tag.strip_prefix("<!--") {
            match comment.find("-->") {
                Some(end) => at += 3 + end + 3,
                None => return false,
            }
            continue;
        }
        let closing = tag.starts_with("</");
        let name_start = if closing { 2 } else { 1 };
        let name_len = tag[name_start..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(tag.len() - name_start);
        let name = &tag[name_start..name_start + name_len];
        if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let Some(end) = tag.find('>') else {
            return false;
        };
        at += end;
        if closing {
            if let Some(index) = open.iter().rposition(|open| *open == name) {
                open.truncate(index);
            }
        } else if RAW_TEXT.contains(&name) && !open.iter().any(|open| matches!(*open, "svg" | "math")) {
            match lower[at..].find(&format!("</{name}")) {
                Some(close) => at += close,
                None => return false,
            }
        } else if !NO_DEPTH.contains(&name) {
            open.push(name);
            if open.len() > limit {
                return true;
            }
        }
    }
    false
}
