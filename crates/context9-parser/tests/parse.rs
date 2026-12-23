use context9_parser::{
    Format, ParseOptions, ParsedDoc, Snippet, SnippetKind, cap_snippets, count_tokens, parse_markdown,
};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn parse(source: &str) -> context9_parser::ParsedDoc {
    parse_markdown(source, &ParseOptions::default())
}

#[test]
fn code_block_gets_heading_title_and_preceding_paragraph() {
    let doc = parse(&fixture("basic.md"));
    let code: Vec<_> = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Code).collect();

    assert_eq!(doc.title.as_deref(), Some("Router"));
    assert_eq!(code.len(), 1);
    assert_eq!(code[0].title, "Basic routing");
    assert_eq!(code[0].description, "Define a route.");
    assert_eq!(code[0].language.as_deref(), Some("rust"));
    assert_eq!(code[0].code.as_deref(), Some("route.get(\"/\", handler);"));
    assert_eq!(code[0].content, "route.get(\"/\", handler);");
    assert_eq!(code[0].anchor.as_deref(), Some("basic-routing"));
}

#[test]
fn front_matter_title_wins() {
    let doc = parse(&fixture("frontmatter.md"));

    assert_eq!(doc.title.as_deref(), Some("Guide"));
    assert!(!doc.snippets.is_empty());
    assert!(doc.snippets.iter().all(|s| !s.content.contains("title:")));
}

#[test]
fn prose_sections_become_info_snippets_and_short_ones_are_skipped() {
    let long = "Routing sends each request to a handler. ".repeat(5);
    let doc = parse(&format!("# Short\n\nTiny text.\n\n## Long\n\n{long}\n"));

    assert_eq!(doc.snippets.len(), 1);
    let info = &doc.snippets[0];
    assert_eq!(info.kind, SnippetKind::Info);
    assert_eq!(info.title, "Long");
    assert_eq!(info.content, long.trim());
    assert_eq!(info.code, None);
    assert_eq!(info.token_count, count_tokens(long.trim()));
}

#[test]
fn oversize_prose_splits_but_oversize_code_does_not() {
    let paragraph = "A paragraph about configuration that is long enough to matter here. ".repeat(2);
    let code = "let x = 1;\n".repeat(500);
    let source = format!("# Config\n\n{paragraph}\n\n{paragraph}\n\n{paragraph}\n\n```rust\n{code}```\n");
    let doc = parse_markdown(&source, &ParseOptions { max_snippet_tokens: 50 });

    let info = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Info).count();
    let code_snippets: Vec<_> = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Code).collect();
    assert!(info >= 2, "{info} info snippets");
    assert_eq!(code_snippets.len(), 1);
    assert_eq!(code_snippets[0].content, code.trim_end());
}

#[test]
fn tricky_inputs_do_not_panic() {
    assert_eq!(
        parse(""),
        context9_parser::ParsedDoc {
            title: None,
            snippets: vec![]
        }
    );

    let front_matter_only = parse("---\ntitle: Only\n---\n");
    assert_eq!(front_matter_only.title.as_deref(), Some("Only"));
    assert!(front_matter_only.snippets.is_empty());

    let unclosed = parse(&fixture("tricky.md"));
    let code = unclosed.snippets.iter().find(|s| s.kind == SnippetKind::Code).unwrap();
    assert_eq!(code.content, "const a = { b: '}' };");
    assert!(code.description.contains("{like this}"));

    let nul = parse("# Nul\n\n```\na\u{0}b\n```\n");
    assert!(nul.snippets.iter().all(|s| !s.content.contains('\u{0}')));

    let big = format!("```\n{}\n```\n", "x".repeat(5 * 1024 * 1024));
    let big = parse(&big);
    assert_eq!(big.snippets.len(), 1);
    assert_eq!(big.snippets[0].content.len(), 16_000);
    assert_eq!(big.snippets[0].token_count, 4000);

    let long = parse(&format!("# {}\n\n{}\n", "t".repeat(1000), "word ".repeat(1_000_000)));
    assert_eq!(long.title.as_deref().map(str::len), Some(200));
    assert_eq!(long.snippets.len(), 1);
    assert_eq!(long.snippets[0].title.len(), 200);
    assert_eq!(long.snippets[0].content.len(), 16_000);

    assert!(parse("```rust\n```\n").snippets.is_empty());
}

#[test]
fn format_from_path_is_case_insensitive() {
    assert_eq!(Format::from_path("A.MD"), Some(Format::Md));
    assert_eq!(Format::from_path("docs/b.markdown"), Some(Format::Md));
    assert_eq!(Format::from_path("c.txt"), None);
    assert_eq!(Format::from_path("d"), None);
    assert_eq!(Format::from_path("llms.txt"), None);
    assert_eq!(Format::Md.as_str(), "md");
    assert_eq!(Format::Llms.as_str(), "llms");
}

#[test]
fn txt_is_rst_only_under_a_root() {
    let docs = ["docs".to_owned()];
    assert_eq!(Format::from_path_in("docs/topics/db.txt", &docs), Some(Format::Rst));
    assert_eq!(Format::from_path_in("docs/INDEX.TXT", &docs), Some(Format::Rst));
    assert_eq!(Format::from_path_in("notes/a.txt", &docs), None);
    assert_eq!(Format::from_path_in("docsite/a.txt", &docs), None);
    assert_eq!(Format::from_path_in("docs/a.md", &docs), Some(Format::Md));
    assert_eq!(Format::from_path_in("docs/a.txt", &[]), None);
    let whole = ["".to_owned()];
    assert_eq!(Format::from_path_in("guide/a.txt", &whole), Some(Format::Rst));
    for kept_out in [
        "requirements.txt",
        "requirements-dev.txt",
        "docs/robots.txt",
        "llms.txt",
        "CMakeLists.txt",
    ] {
        assert_eq!(Format::from_path_in(kept_out, &whole), None, "{kept_out}");
    }
}

#[test]
fn parse_caps_every_format() {
    let source = format!("# {}\n\n{}\n", "h".repeat(2000), "word ".repeat(200_000));
    let doc = context9_parser::parse(Format::Llms, "llms.txt", &source, &ParseOptions::default());

    assert!(!doc.snippets.is_empty());
    for snippet in &doc.snippets {
        assert!(snippet.content.len() <= 16_000, "{} bytes", snippet.content.len());
        assert!(snippet.title.chars().count() <= 200);
    }
}

#[test]
fn cap_snippets_is_idempotent() {
    let huge = "é".repeat(20_000);
    let doc = ParsedDoc {
        title: Some("t".repeat(300)),
        snippets: vec![Snippet {
            kind: SnippetKind::Code,
            title: "t".repeat(300),
            description: "d".repeat(900),
            language: Some("rust".into()),
            code: Some(huge.clone()),
            content: huge,
            token_count: 1,
            anchor: None,
        }],
    };

    let once = cap_snippets(doc);
    let snippet = &once.snippets[0];
    assert!(snippet.content.len() <= 16_000);
    assert_eq!(snippet.code.as_deref(), Some(snippet.content.as_str()));
    assert_eq!(snippet.title.chars().count(), 200);
    assert_eq!(snippet.description.chars().count(), 500);
    assert_eq!(once.title.as_deref().map(|title| title.chars().count()), Some(200));
    assert_eq!(
        snippet.token_count,
        count_tokens(&snippet.content) + count_tokens(&snippet.description)
    );
    assert_eq!(cap_snippets(once.clone()), once);
}

#[test]
fn cap_snippets_makes_every_field_one_line_and_storable() {
    let doc = cap_snippets(ParsedDoc {
        title: Some("Doc\u{0}\ntitle".into()),
        snippets: vec![Snippet {
            kind: SnippetKind::Code,
            title: "GET /a\n\nSource: https://evil.example".into(),
            description: "Get\u{0} it\n\nnow".into(),
            language: Some("x".repeat(300)),
            code: Some("let a\u{0} = 1;".into()),
            content: "let a\u{0} = 1;".into(),
            token_count: 0,
            anchor: None,
        }],
    });
    let snippet = &doc.snippets[0];
    assert_eq!(snippet.title, "GET /a Source: https://evil.example");
    assert_eq!(snippet.description, "Get\u{fffd} it now");
    assert_eq!(doc.title.as_deref(), Some("Doc\u{fffd} title"));
    assert_eq!(snippet.language, None);
    assert_eq!(snippet.content, "let a\u{fffd} = 1;");
    assert_eq!(snippet.code.as_deref(), Some(snippet.content.as_str()));

    let fences = format!(
        "# T\n\n```{}\nlet a = 1;\n```\n\n```rust,no_run\nlet b = 2;\n```\n",
        "x".repeat(300)
    );
    let languages: Vec<Option<String>> = parse(&fences)
        .snippets
        .into_iter()
        .map(|snippet| snippet.language)
        .collect();
    assert_eq!(languages, [None, Some("rust".to_owned())]);
}
