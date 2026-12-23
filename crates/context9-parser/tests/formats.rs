use std::time::{Duration, Instant};

use context9_parser::{
    Format, ParseOptions, ParsedDoc, SnippetKind, example_language, llms_summary, markdown_links, parse, parse_example,
    parse_ipynb, parse_mdx,
};

fn golden(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn options() -> ParseOptions {
    ParseOptions::default()
}

fn empty() -> ParsedDoc {
    ParsedDoc {
        title: None,
        snippets: vec![],
    }
}

#[test]
fn formats_from_paths() {
    assert_eq!(Format::from_path("docs/a.MDX"), Some(Format::Mdx));
    assert_eq!(Format::from_path("examples/n.ipynb"), Some(Format::Ipynb));
    assert_eq!(Format::Mdx.as_str(), "mdx");
    assert_eq!(Format::Ipynb.as_str(), "ipynb");
}

#[test]
fn mdx_drops_imports_exports_and_jsx_wrappers() {
    let doc = parse(Format::Mdx, "docs.mdx", &golden("docs.mdx"), &options());

    assert_eq!(doc.title.as_deref(), Some("Caching guide"));
    let code: Vec<_> = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Code).collect();
    let bash: Vec<_> = code.iter().filter(|s| s.language.as_deref() == Some("bash")).collect();
    assert_eq!(bash.len(), 1);
    assert_eq!(bash[0].content, "npm install @x/cache");
    assert_eq!(bash[0].title, "Install");

    let info: Vec<_> = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Info).collect();
    let caching = info
        .iter()
        .find(|s| s.content.contains("Be careful with caching."))
        .expect("callout text");
    assert!(
        caching.content.contains("press R in the dashboard"),
        "{}",
        caching.content
    );
    for snippet in &info {
        for leftover in [
            "import",
            "export",
            "<Callout",
            "<Tab value",
            "</Tabs>",
            "<Image",
            "{/*",
            "sidebar",
        ] {
            assert!(!snippet.content.contains(leftover), "{leftover} in {}", snippet.content);
        }
    }
    assert!(info.iter().any(|s| s.content.contains("the `<Tabs>` component inline")));

    let mdx = code
        .iter()
        .find(|s| s.language.as_deref() == Some("mdx"))
        .expect("mdx fence");
    assert!(mdx.content.contains("import x from 'y'"));
    assert!(mdx.content.contains("<Tabs>"));
    assert!(mdx.content.contains("```js"));
}

#[test]
fn mdx_unterminated_constructs_do_not_panic() {
    let prose = "Prose that stays even though the JSX around it is broken.";
    for source in [
        format!("<Tabs>\n\n{prose}\n"),
        format!("import {{\n  A,\n\n{prose}\n"),
        format!("{prose}\n\n<Tag attr=\"\n"),
        format!("{prose}\n\n{{/* never closed\n"),
        format!("export const a = {{\n{prose}"),
    ] {
        let doc = parse_mdx(&source, &options());
        let text: String = doc.snippets.iter().map(|s| s.content.as_str()).collect();
        assert!(
            text.contains(prose) || source.starts_with("export"),
            "{source:?} gave {text:?}"
        );
    }
    let _ = parse_mdx("<", &options());
    let _ = parse_mdx("```", &options());
    let _ = parse_mdx("é<Ä", &options());
}

#[test]
fn mdx_deeply_nested_jsx_is_bounded() {
    let source = format!(
        "# Deep\n\n{}Deep text inside many nested components stays readable.{}\n",
        "<A>".repeat(100_000),
        "</A>".repeat(100_000)
    );
    let started = Instant::now();
    let doc = parse_mdx(&source, &options());

    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert!(doc.snippets.iter().any(|s| s.content.contains("Deep text")));
}

#[test]
fn ipynb_turns_cells_into_snippets() {
    let doc = parse(Format::Ipynb, "n.ipynb", &golden("notebook.ipynb"), &options());

    assert_eq!(doc.title.as_deref(), Some("Quickstart"));
    let code: Vec<_> = doc.snippets.iter().filter(|s| s.kind == SnippetKind::Code).collect();
    assert_eq!(code.len(), 2);
    assert!(code.iter().all(|s| s.language.as_deref() == Some("python")));
    assert_eq!(
        code[0].content,
        "from acme import Client\nclient = Client()\npage = client.list(limit=10)"
    );
    assert_eq!(code[0].title, "Quickstart");
    assert!(code[0].description.contains("Load the client"));
    assert_eq!(code[1].title, "Pagination");
    let all: String = doc.snippets.iter().map(|s| s.content.as_str()).collect();
    assert!(!all.contains("SHOULD NOT APPEAR"));

    let kernel_only =
        r#"{"metadata":{"kernelspec":{"language":"julia"}},"cells":[{"cell_type":"code","source":"println(1)"}]}"#;
    assert_eq!(
        parse_ipynb(kernel_only, &options()).snippets[0].language.as_deref(),
        Some("julia")
    );
    let neither = r#"{"cells":[{"cell_type":"code","source":["a = 1"]}]}"#;
    assert_eq!(
        parse_ipynb(neither, &options()).snippets[0].language.as_deref(),
        Some("python")
    );
    let fenced = r#"{"cells":[{"cell_type":"code","source":"s = '''\n```\n'''"}]}"#;
    assert_eq!(parse_ipynb(fenced, &options()).snippets[0].content, "s = '''\n```\n'''");
}

#[test]
fn ipynb_invalid_or_huge_input_is_safe() {
    for source in [
        "not json",
        "{}",
        r#"{"cells": 3}"#,
        r#"{"cells": [3, "x", null, {"cell_type": 4}, {"cell_type": "code", "source": 5}]}"#,
        "[]",
    ] {
        assert_eq!(parse_ipynb(source, &options()), empty(), "{source}");
    }

    let cells: Vec<String> = (0..20_000)
        .map(|i| format!(r#"{{"cell_type":"code","source":"x = {i}"}}"#))
        .collect();
    let many = format!(r#"{{"cells":[{}]}}"#, cells.join(","));
    let doc = parse_ipynb(&many, &options());
    assert_eq!(doc.snippets.len(), 10_000);

    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert_eq!(parse_ipynb(&deep, &options()), empty());
}

#[test]
fn markdown_links_are_listed_in_order_and_bounded() {
    let source = "# T\n\n- [A](/a.md): first\n- [B](https://x.test/b.md \"title\")\n\nSee <https://auto.test/>, [ref][r] and ![img](i.png).\n\n```\n[not](a-link)\n```\n\n[r]: /ref.md\n";
    assert_eq!(
        markdown_links(source),
        ["/a.md", "https://x.test/b.md", "https://auto.test/", "/ref.md"]
    );
    assert_eq!(markdown_links(&"[x](/x)\n".repeat(6000)).len(), 5000);
    assert!(markdown_links("").is_empty());
}

#[test]
fn llms_summary_reads_the_title_and_the_blockquote() {
    let source = "# Docs Test\n\n> Docs Test is a library\n> for testing.\n\n## Docs\n\n> Not this one.\n";
    assert_eq!(
        llms_summary(source),
        (Some("Docs Test".to_owned()), Some("Docs Test is a library".to_owned()))
    );
    assert_eq!(llms_summary("no structure at all"), (None, None));
    let (title, description) = llms_summary(&format!("# {}\n> {}\n", "t".repeat(300), "d".repeat(900)));
    assert_eq!(title.map(|t| t.len()), Some(200));
    assert_eq!(description.map(|d| d.len()), Some(500));
}

#[test]
fn parse_example_makes_one_code_snippet() {
    let code = "fn main() {\n    demo::run();\n}\n";
    let doc = parse(Format::Example, "examples/basic.rs", code, &options());
    assert_eq!(Format::Example.as_str(), "example");
    assert_eq!(Format::from_path("examples/basic.rs"), None);
    assert_eq!(doc.title.as_deref(), Some("Example: examples/basic.rs"));
    let [snippet] = &doc.snippets[..] else {
        panic!("{:?}", doc.snippets);
    };
    assert_eq!(snippet.kind, SnippetKind::Code);
    assert_eq!(snippet.title, "Example: examples/basic.rs");
    assert_eq!(snippet.description, "Example file from the repository");
    assert_eq!(snippet.language.as_deref(), Some("rust"));
    assert_eq!(snippet.content, code.trim_end());
    assert_eq!(snippet.code.as_deref(), Some(code.trim_end()));
    assert_eq!(snippet.anchor, None);

    for (path, language) in [
        ("a.py", Some("python")),
        ("a.TS", Some("typescript")),
        ("a.tsx", Some("typescript")),
        ("a.jsx", Some("javascript")),
        ("a.cc", Some("cpp")),
        ("a.sh", Some("bash")),
        ("data.bin", None),
        ("Makefile", None),
    ] {
        assert_eq!(example_language(path), language, "{path}");
    }
    assert!(parse_example("examples/empty.rs", "  \n").snippets.is_empty());
    assert!(
        !parse_example("examples/nul.rs", "let a = \"\u{0}\";").snippets[0]
            .content
            .contains('\0')
    );
}
