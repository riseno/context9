use std::time::{Duration, Instant};

use context9_parser::{Format, ParseOptions, ParsedDoc, SnippetKind, html_links, html_meta, parse, parse_html};

fn page() -> String {
    std::fs::read_to_string(format!("{}/tests/golden/page.html", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn text(doc: &ParsedDoc) -> String {
    doc.snippets.iter().map(|s| format!("{}\n", s.content)).collect()
}

#[test]
fn formats_from_paths() {
    assert_eq!(Format::from_path("a.html"), Some(Format::Html));
    assert_eq!(Format::from_path("b.HTM"), Some(Format::Html));
    assert_eq!(Format::Html.as_str(), "html");
}

#[test]
fn boilerplate_is_removed_and_content_kept() {
    let doc = parse(Format::Html, "page.html", &page(), &ParseOptions::default());
    let all = text(&doc);

    assert_eq!(doc.title.as_deref(), Some("Routing"));
    assert!(all.contains("maps each incoming request to a handler"), "{all}");
    assert!(all.contains("Handlers run in the order they were registered."), "{all}");
    assert!(all.contains("router.post"), "{all}");
    let js: Vec<_> = doc
        .snippets
        .iter()
        .filter(|s| s.kind == SnippetKind::Code && s.language.as_deref() == Some("js"))
        .collect();
    assert_eq!(js.len(), 1);
    assert_eq!(js[0].content, "router.get(\"/users/:id\", showUser);");
    assert_eq!(js[0].title, "Defining routes");
    for gone in [
        "SITE HEADER",
        "NAV TEXT",
        "COOKIE TEXT",
        "SIDEBAR TEXT",
        "BREADCRUMB TEXT",
        "EDIT TEXT",
        "FOOTER TEXT",
        "tracking",
        "circle",
        "svg",
        "Accept",
    ] {
        assert!(!all.contains(gone), "{gone} in {all}");
    }

    let bare = "<html><head><title>Bare</title></head><body><nav>NAV</nav><p>A page without a main element still has content worth indexing.</p><footer>FOOT</footer></body></html>";
    let doc = parse_html(bare, &ParseOptions::default());
    assert_eq!(doc.title.as_deref(), Some("Bare"));
    let all = text(&doc);
    assert!(all.contains("still has content worth indexing"), "{all}");
    assert!(!all.contains("NAV") && !all.contains("FOOT"), "{all}");
    assert!(doc.snippets.iter().all(|s| s.title == "Bare"));
}

#[test]
fn title_and_links_and_meta() {
    let meta = html_meta(&page());
    assert_eq!(meta.title.as_deref(), Some("Routing | Acme Docs"));
    assert_eq!(
        meta.description.as_deref(),
        Some("How the Acme router maps requests to handlers.")
    );

    let links = html_links(&page());
    assert_eq!(links[..3], ["/", "/docs/intro", "/docs/routing"]);
    for href in [
        "https://example.com/spec",
        "javascript:alert(1)",
        "mailto:docs@example.com",
        "/privacy",
    ] {
        assert!(links.iter().any(|link| link == href), "{href} in {links:?}");
    }

    let untitled = html_meta(&format!("<h1>  First   heading </h1><p>x</p><title></title>{}", ""));
    assert_eq!(untitled.title.as_deref(), Some("First heading"));
    let long = html_meta(&format!(
        "<title>{}</title><meta name=\"description\" content=\"{}\">",
        "t".repeat(500),
        "d".repeat(900)
    ));
    assert_eq!(long.title.map(|title| title.len()), Some(200));
    assert_eq!(long.description.map(|description| description.len()), Some(500));

    let many = "<a href=\"/x\">x</a>".repeat(6000);
    assert_eq!(html_links(&many).len(), 5000);
}

#[test]
fn hostile_html_is_safe() {
    let started = Instant::now();
    let deep = format!("{}deep{}", "<div>".repeat(100_000), "</div>".repeat(100_000));
    assert_eq!(
        parse_html(&deep, &ParseOptions::default()),
        ParsedDoc {
            title: None,
            snippets: vec![]
        }
    );
    assert!(html_links(&deep).is_empty());
    let stray = "<div></span>".repeat(100_000);
    assert!(parse_html(&stray, &ParseOptions::default()).snippets.is_empty());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

    let script = format!(
        "<p>Script-heavy pages are still read when their markup is shallow.</p><script>{}</script>",
        "if (a<b) {}".repeat(10_000)
    );
    assert!(!parse_html(&script, &ParseOptions::default()).snippets.is_empty());

    for source in [
        "<div><p>unclosed <b>tags",
        "<",
        "\u{0}\u{1}\u{fffd}<<>>&&;;",
        "<p>nul \u{0} byte in prose that is long enough</p>",
    ] {
        let _ = parse_html(source, &ParseOptions::default());
    }
    let nul = parse_html(
        "<p>A NUL \u{0} byte inside prose that is long enough to keep.</p>",
        &ParseOptions::default(),
    );
    assert!(text(&nul).contains("byte inside prose"));

    let big = format!("<main><pre><code>{}</code></pre></main>", "x".repeat(2_000_000));
    let doc = parse_html(&big, &ParseOptions::default());
    assert_eq!(doc.snippets.len(), 1);
    assert!(doc.snippets[0].content.len() <= 16_000);
}

#[test]
fn nesting_the_scan_misses_is_still_refused() {
    let pages = [
        // The parser ignores the `/` on a `div`, so each one nests.
        "<div/>".repeat(5_000),
        // Inside `svg`, `style` holds markup, not text.
        format!("<svg><style>{}", "<div>".repeat(50_000)),
    ];
    // Tokio's worker and blocking threads have 2 MiB stacks.
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            for page in pages {
                let started = Instant::now();
                assert!(parse_html(&page, &ParseOptions::default()).snippets.is_empty());
                assert!(html_links(&page).is_empty());
                assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
            }
        })
        .unwrap()
        .join()
        .unwrap();

    // The parser adds a `tbody`, `tr` and `td` to each table, which the scan counts once.
    let tables = format!(
        "<main>{}<p>Prose at the top of a hostile tower of nested tables.</p></main>",
        "<table><td>".repeat(200)
    );
    assert!(parse_html(&tables, &ParseOptions::default()).snippets.is_empty());

    let icons = format!(
        "<main><svg>{}</svg><p>Pages with inline icons are still read as documentation.</p></main>",
        "<path d=\"M0 0\"/>".repeat(20)
    );
    assert!(text(&parse_html(&icons, &ParseOptions::default())).contains("inline icons"));
}
