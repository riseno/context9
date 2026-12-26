use context9_core::{ContextSnippet, format_context};

const DASHES: &str = "\n\n--------------------------------\n\n";

fn prose(title: &str, url: &str, content: &str) -> ContextSnippet {
    ContextSnippet {
        kind: "info".into(),
        title: title.into(),
        description: String::new(),
        language: None,
        code: None,
        content: content.into(),
        source_url: url.into(),
        token_count: 10,
        page_title: None,
        source_file: "docs/guide.md".into(),
    }
}

fn code(title: &str, url: &str, code: &str) -> ContextSnippet {
    ContextSnippet {
        kind: "code".into(),
        description: "Define a route.".into(),
        language: Some("rust".into()),
        code: Some(code.into()),
        ..prose(title, url, code)
    }
}

#[test]
fn a_sections_prose_and_code_share_one_heading() {
    let code = code("Routing", "https://a", "get();");
    let prose = prose("Routing", "https://a", "Routes map paths.");
    let block = "### Routing\n\nSource: https://a\n\nRoutes map paths.\n\nDefine a route.\n\n```rust\nget();\n```";

    // The prose leads whichever of the two ranked first.
    assert_eq!(format_context(&[code.clone(), prose.clone()], None), block);
    assert_eq!(format_context(&[prose, code], None), block);
}

#[test]
fn different_sections_with_one_title_stay_apart() {
    let text = format_context(
        &[
            prose("Usage", "https://a", "one"),
            prose("Usage", "https://b", "two"),
            prose("Options", "https://a", "three"),
        ],
        None,
    );

    assert_eq!(
        text,
        [
            "### Usage\n\nSource: https://a\n\none",
            "### Usage\n\nSource: https://b\n\ntwo",
            "### Options\n\nSource: https://a\n\nthree",
        ]
        .join(DASHES)
    );
}

#[test]
fn rank_order_follows_the_best_snippet() {
    let text = format_context(
        &[
            code("Routing", "https://a", "get();"),
            prose("Views", "https://b", "Views render."),
            prose("Routing", "https://a", "Routes map paths."),
        ],
        Some("showing v1"),
    );

    assert_eq!(
        text,
        format!(
            "Note: showing v1.\n\n### Routing\n\nSource: https://a\n\nRoutes map paths.\n\nDefine a route.\n\n```rust\nget();\n```{DASHES}### Views\n\nSource: https://b\n\nViews render."
        )
    );
}

#[test]
fn a_description_its_prose_already_says_is_left_out() {
    let code = code("Routing", "https://a", "get();");
    let prose = prose(
        "Routing",
        "https://a",
        "Routes map paths.\nDefine  a\nroute. Then serve.",
    );

    assert_eq!(
        format_context(&[code.clone(), prose.clone()], None),
        "### Routing\n\nSource: https://a\n\nRoutes map paths.\nDefine  a\nroute. Then serve.\n\n```rust\nget();\n```"
    );
    // Another section's prose does not count.
    let elsewhere = ContextSnippet {
        source_url: "https://b".into(),
        ..prose
    };
    assert!(format_context(&[code, elsewhere], None).contains("Define a route.\n\n```rust"));
}
