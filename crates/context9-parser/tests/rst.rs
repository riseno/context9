use std::time::{Duration, Instant};

use context9_parser::{Format, ParseOptions, ParsedDoc, Snippet, SnippetKind, parse, parse_rst};

fn guide() -> ParsedDoc {
    let source = std::fs::read_to_string(format!("{}/tests/golden/guide.rst", env!("CARGO_MANIFEST_DIR"))).unwrap();
    parse(Format::Rst, "guide.rst", &source, &ParseOptions::default())
}

fn code<'a>(doc: &'a ParsedDoc, language: Option<&str>) -> Vec<&'a Snippet> {
    doc.snippets
        .iter()
        .filter(|s| s.kind == SnippetKind::Code && s.language.as_deref() == language)
        .collect()
}

/// Every snippet's content, with runs of whitespace as one space.
fn all_text(doc: &ParsedDoc) -> String {
    let text: Vec<&str> = doc.snippets.iter().map(|s| s.content.as_str()).collect();
    text.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn format_from_path() {
    assert_eq!(Format::from_path("docs/guide.RST"), Some(Format::Rst));
    assert_eq!(Format::Rst.as_str(), "rst");
}

#[test]
fn sections_get_levels_in_order_of_first_appearance() {
    let doc = guide();

    assert_eq!(doc.title.as_deref(), Some("Router Guide"));
    let titles: Vec<&str> = doc.snippets.iter().map(|s| s.title.as_str()).collect();
    for title in ["Router Guide", "Installation", "Routing", "Advanced"] {
        assert!(titles.contains(&title), "{title} in {titles:?}");
    }
    let routing = doc.snippets.iter().find(|s| s.title == "Routing").unwrap();
    assert_eq!(routing.anchor.as_deref(), Some("routing"));

    let levels = parse_rst(
        "Top\n===\n\nSub\n---\n\nSubsub\n~~~~~~\n\nAgain\n-----\n",
        &ParseOptions::default(),
    );
    assert_eq!(levels.title.as_deref(), Some("Top"));
}

#[test]
fn code_directives_and_literal_blocks_become_code() {
    let doc = guide();

    let python = code(&doc, Some("python"));
    assert_eq!(python.len(), 1);
    assert_eq!(python[0].content, "from router import Router\n\napp = Router()");
    assert!(!python[0].content.contains("linenos"));
    assert_eq!(code(&doc, Some("rust"))[0].content, "router.add(\"/\", home);");
    assert_eq!(code(&doc, Some("js"))[0].content, "router.get('/a', a);");

    let literal = code(&doc, None);
    assert_eq!(literal.len(), 1);
    assert_eq!(literal[0].content, "pip install router\nrouter --version");
    assert_eq!(
        literal[0].description,
        "Install the package with pip before you write any routes:"
    );
}

#[test]
fn admonitions_become_labelled_quotes() {
    let text = all_text(&guide());

    assert!(text.contains("> **Note:** The router is not thread safe"), "{text}");
    assert!(text.contains("> **Warning:** Never route untrusted paths"), "{text}");
    assert!(text.contains("> **Tip:** Name your routes"), "{text}");
    assert!(text.contains("> **Added in 2.0:** Routes may carry a name."), "{text}");
}

#[test]
fn includes_degrade_and_build_directives_are_dropped() {
    let text = all_text(&guide());

    assert!(text.contains("(see `../examples/a.py`)"), "{text}");
    for gone in [
        "maxdepth",
        "install api",
        "router.core",
        ":members:",
        "diagram.png",
        "only in the HTML build",
        "this is a comment",
        "must not appear",
        ".. _",
        "toctree",
    ] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
    assert!(text.contains("Unknown directives keep their body as readable text here."));
}

#[test]
fn roles_and_inline_literals_convert() {
    let text = all_text(&guide());

    assert!(text.contains("See the install notes and call `router.route`"), "{text}");
    assert!(text.contains("use `Router.new()` directly"), "{text}");
    assert!(text.contains("Use `add` to register"), "{text}");
    assert!(
        !text.contains(":ref:") && !text.contains(":func:") && !text.contains("``"),
        "{text}"
    );
}

#[test]
fn rst_never_panics() {
    let fragments = [
        ".. ",
        "::",
        "=====",
        "    ",
        ":role:`x`",
        "\n",
        "\t",
        "``",
        "-----",
        "é",
        "word",
        "*",
        "`",
        "_",
        ">",
    ];
    let mut state: u64 = 42;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize
    };
    for _ in 0..1000 {
        let mut source = String::new();
        for _ in 0..next() % 200 {
            match next() % 4 {
                0 => source.push(char::from(b' ' + (next() % 95) as u8)),
                _ => source.push_str(fragments[next() % fragments.len()]),
            }
        }
        let _ = parse_rst(&source, &ParseOptions::default());
    }
}

#[test]
fn huge_and_deep_inputs_are_fast() {
    let started = Instant::now();
    let _ = parse_rst(&".. ".repeat(500_000), &ParseOptions::default());
    let deep: String = (0..100_000)
        .map(|i| format!("{}.. note:: level {i}\n", " ".repeat(i % 100)))
        .collect();
    let _ = parse_rst(&deep, &ParseOptions::default());
    let unterminated = format!(".. code-block:: python\n{}", "   x = 1\n".repeat(100_000));
    let doc = parse_rst(&unterminated, &ParseOptions::default());

    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(doc.snippets.len(), 1);
}

#[test]
fn a_line_of_colons_is_linear() {
    // Every `:` starts a role candidate whose name runs to the end of the line.
    let line = "a:".repeat(50_000);
    let started = Instant::now();
    let doc = parse_rst(&format!("Title\n=====\n\n{line}\n"), &ParseOptions::default());
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert!(!doc.snippets.is_empty());
    let role = parse_rst(
        "Call :py:func:`run` to start the server and serve requests.\n",
        &ParseOptions::default(),
    );
    assert!(all_text(&role).contains("`run`"), "{}", all_text(&role));
}
