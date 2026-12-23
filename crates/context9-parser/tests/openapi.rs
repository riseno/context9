use std::time::{Duration, Instant};

use context9_parser::{Format, ParseOptions, ParsedDoc, Snippet, SnippetKind, openapi_info, parse, parse_openapi};
use serde_json::{Value, json};

fn golden(name: &str) -> String {
    std::fs::read_to_string(format!("{}/tests/golden/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn options() -> ParseOptions {
    ParseOptions::default()
}

fn info_titled<'a>(doc: &'a ParsedDoc, title: &str) -> &'a Snippet {
    doc.snippets
        .iter()
        .find(|snippet| snippet.kind == SnippetKind::Info && snippet.title == title)
        .unwrap_or_else(|| panic!("no info snippet {title}"))
}

/// A 3.0 spec with `paths` and `components` as given.
fn spec(paths: Value, components: Value) -> String {
    json!({
        "openapi": "3.0.0",
        "info": { "title": "T", "version": "1" },
        "paths": paths,
        "components": components,
    })
    .to_string()
}

#[test]
fn petstore_operations_become_snippets() {
    let doc = parse(Format::Openapi, "openapi.json", &golden("petstore.json"), &options());
    assert_eq!(Format::Openapi.as_str(), "openapi");
    assert_eq!(Format::from_path("openapi.json"), None);
    assert_eq!(doc.title.as_deref(), Some("Petstore"));

    let titles: Vec<&str> = doc
        .snippets
        .iter()
        .filter(|snippet| snippet.kind == SnippetKind::Info)
        .map(|snippet| snippet.title.as_str())
        .collect();
    assert_eq!(titles, ["GET /pets", "POST /pets", "GET /pets/{petId}"]);

    let list = info_titled(&doc, "GET /pets");
    assert_eq!(list.description, "List all pets");
    assert_eq!(list.anchor.as_deref(), Some("get-pets"));
    for text in [
        "Returns the pets in the store",
        "| limit | query | yes | integer (int32) | How many pets to return at one time (max 100) |",
        "| cursor | query | no | string | Where the page starts |",
        "200",
        "A paged array of pets",
        "- name: string, required. The pet's name",
        "default",
        "Unexpected error",
    ] {
        assert!(list.content.contains(text), "{text} in {}", list.content);
    }

    let one = info_titled(&doc, "GET /pets/{petId}");
    for text in [
        "| petId | path | yes | string |",
        "200",
        "The pet",
        "404",
        "No pet has that id",
    ] {
        assert!(one.content.contains(text), "{text} in {}", one.content);
    }

    let create = info_titled(&doc, "POST /pets");
    assert!(create.content.contains("Request body"), "{}", create.content);
    assert!(create.content.contains("- tag: string"), "{}", create.content);

    let code = |language: &str| -> Vec<&Snippet> {
        doc.snippets
            .iter()
            .filter(|snippet| snippet.kind == SnippetKind::Code && snippet.language.as_deref() == Some(language))
            .collect()
    };
    let json_examples = code("json");
    assert_eq!(json_examples.len(), 2);
    assert!(json_examples.iter().any(|snippet| snippet.title == "POST /pets"
        && serde_json::from_str::<Value>(&snippet.content).ok() == Some(json!({ "name": "Rex", "tag": "dog" }))));
    assert!(json_examples.iter().any(|snippet| snippet.title == "GET /pets/{petId}"));

    let curls = code("bash");
    assert_eq!(curls.len(), 3);
    assert!(curls.iter().all(|snippet| snippet.content.starts_with("curl")));
    assert!(
        curls[0]
            .content
            .contains("\"https://petstore.example.com/v1/pets?limit=20\""),
        "{}",
        curls[0].content
    );
    assert!(
        curls[1].content.contains("-d '{\"name\":\"Rex\",\"tag\":\"dog\"}'"),
        "{}",
        curls[1].content
    );

    let info = openapi_info(&golden("petstore.json")).expect("info");
    assert_eq!(info.title, "Petstore");
    assert_eq!(
        info.description.as_deref(),
        Some("A sample API that manages the pets in a store.")
    );
    assert_eq!(info.version, "1.0.0");
}

#[test]
fn yaml_and_json_give_the_same_snippets() {
    let from_json = parse_openapi(&golden("petstore.json"), &options());
    let from_yaml = parse_openapi(&golden("petstore.yaml"), &options());
    assert!(!from_yaml.snippets.is_empty());
    assert_eq!(from_json, from_yaml);
    assert_eq!(openapi_info(&golden("petstore.yaml")).expect("info").version, "1.0.0");
}

#[test]
fn refs_resolve_locally_and_cycles_terminate() {
    let source = spec(
        json!({ "/a": { "post": {
            "summary": "Make an A",
            "parameters": [{ "$ref": "#/components/parameters/Chain1" }],
            "requestBody": { "content": { "application/json": { "schema": { "$ref": "#/components/schemas/A" } } } },
            "responses": { "200": { "description": "ok" } }
        } } }),
        json!({
            "parameters": {
                "Chain1": { "$ref": "#/components/parameters/Chain2" },
                "Chain2": { "name": "depth", "in": "query", "schema": { "type": "integer" } },
                "Loop": { "$ref": "#/components/parameters/Loop" }
            },
            "schemas": {
                "A": { "type": "object", "properties": { "a_field": { "type": "string" }, "b": { "$ref": "#/components/schemas/B" } } },
                "B": { "type": "object", "properties": { "b_field": { "type": "integer" }, "a": { "$ref": "#/components/schemas/A" } } }
            }
        }),
    );
    let started = Instant::now();
    let doc = parse_openapi(&source, &options());
    assert!(started.elapsed() < Duration::from_secs(1));
    let content = &info_titled(&doc, "POST /a").content;
    for text in [
        "| depth | query |",
        "- a_field: string",
        "- b: B",
        "- b_field: integer",
        "- a: A",
    ] {
        assert!(content.contains(text), "{text} in {content}");
    }
    assert_eq!(content.matches("a_field").count(), 1, "{content}");

    let looping = spec(
        json!({ "/l": { "get": {
            "parameters": [{ "$ref": "#/components/parameters/Loop" }],
            "responses": { "200": { "description": "ok" } }
        } } }),
        json!({ "parameters": { "Loop": { "$ref": "#/components/parameters/Loop" } } }),
    );
    assert!(!parse_openapi(&looping, &options()).snippets.is_empty());
}

#[test]
fn external_refs_are_omitted_not_fetched() {
    let source = spec(
        json!({ "/e": { "get": {
            "parameters": [{ "$ref": "https://evil.example/param.json" }],
            "responses": { "200": { "$ref": "file:///etc/passwd" }, "201": { "$ref": "other.yaml#/x" } }
        } } }),
        json!({}),
    );
    let doc = parse_openapi(&source, &options());
    let content = &info_titled(&doc, "GET /e").content;
    assert_eq!(content.matches("(external reference omitted)").count(), 3, "{content}");
    assert!(!content.contains("root:"));
}

#[test]
fn yaml_aliases_are_rejected() {
    let bomb = golden("bomb.yaml");
    let started = Instant::now();
    let error = openapi_info(&bomb).err().expect("bomb rejected");
    assert!(error.contains("anchors and aliases"), "{error}");
    assert_eq!(
        parse_openapi(&bomb, &options()),
        ParsedDoc {
            title: None,
            snippets: vec![]
        }
    );
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());

    let markdown = "openapi: 3.0.0\ninfo:\n  title: Md\n  version: '1'\n  description: |\n    Lists pets.\n    - *cats* and dogs\npaths: {}\n";
    assert!(openapi_info(markdown).is_ok());
}

#[test]
fn swagger_2_is_rejected() {
    let swagger = r#"{"swagger": "2.0", "info": {"title": "Old", "version": "1"}, "paths": {}}"#;
    assert_eq!(
        openapi_info(swagger).err().as_deref(),
        Some("only OpenAPI 3.x is supported")
    );
    assert!(parse_openapi(swagger, &options()).snippets.is_empty());
    for source in ["", "not: [valid", "{\"openapi\": 3}", "[]"] {
        assert!(openapi_info(source).is_err(), "{source}");
    }
    assert_eq!(openapi_info("{ nope").err().as_deref(), Some("not valid JSON or YAML"));
    let v31 = r#"{"openapi": "3.1.0", "info": {"title": "New", "version": "2"}, "paths": {}}"#;
    assert_eq!(openapi_info(v31).expect("3.1").title, "New");
}

#[test]
fn one_megabyte_description_is_capped() {
    let source = spec(
        json!({ "/big": { "get": {
            "summary": "s".repeat(10_000),
            "description": "word ".repeat(200_000),
            "responses": { "200": { "description": "ok" } }
        } } }),
        json!({}),
    );
    let doc = parse_openapi(&source, &options());
    assert!(!doc.snippets.is_empty());
    for snippet in &doc.snippets {
        assert!(snippet.content.len() <= 16_000, "{}", snippet.content.len());
        assert!(snippet.description.chars().count() <= 500);
    }
}

#[test]
fn five_thousand_operations_are_bounded() {
    let paths: serde_json::Map<String, Value> = (0..5000)
        .map(|index| {
            (
                format!("/op{index}"),
                json!({ "get": { "summary": "op", "responses": { "200": { "description": "ok" } } } }),
            )
        })
        .collect();
    let started = Instant::now();
    let doc = parse_openapi(&spec(Value::Object(paths), json!({})), &options());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    let infos: Vec<&Snippet> = doc
        .snippets
        .iter()
        .filter(|snippet| snippet.kind == SnippetKind::Info)
        .collect();
    assert_eq!(infos.len(), 2001);
    assert_eq!(infos[0].title, "GET /op0");
    assert!(
        infos[2000].content.contains("3000 more operations were not indexed"),
        "{}",
        infos[2000].content
    );
}

/// A spec whose request body schema nests `levels` objects deep.
fn nested_schema_spec(levels: usize) -> String {
    let head = r#"{"openapi":"3.0.0","info":{"title":"D","version":"1"},"paths":{"/d":{"post":{"requestBody":{"content":{"application/json":{"schema":"#;
    let tail = r#"}}},"responses":{}}}}}"#;
    [
        head,
        &r#"{"type":"object","properties":{"x":"#.repeat(levels),
        r#"{"type":"string"}"#,
        &"}}".repeat(levels),
        tail,
    ]
    .concat()
}

#[test]
fn deeply_nested_json_does_not_crash() {
    let nested = nested_schema_spec(30);
    serde_json::from_str::<Value>(&nested).expect("valid JSON");
    let doc = parse_openapi(&nested, &options());
    let content = &info_titled(&doc, "POST /d").content;
    let levels = content.matches("- x: object").count();
    assert!((1..=6).contains(&levels), "{content}");

    let started = Instant::now();
    let deep = nested_schema_spec(100_000);
    assert!(parse_openapi(&deep, &options()).snippets.is_empty());
    assert!(openapi_info(&deep).is_err());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

#[test]
fn shared_refs_expand_within_a_budget() {
    // Each schema is `allOf` the next one twice and writes nothing, so expanding every branch
    // takes 2^levels steps and never reaches the output cap.
    let levels = 20;
    let mut schemas: serde_json::Map<String, Value> = (0..levels)
        .map(|index| {
            let next = json!({ "$ref": format!("#/components/schemas/S{}", index + 1) });
            (format!("S{index}"), json!({ "allOf": [next, next] }))
        })
        .collect();
    schemas["S0"]["properties"] = json!({ "top": { "type": "string" } });
    let source = spec(
        json!({ "/s": { "post": {
            "requestBody": { "content": { "application/json": { "schema": { "$ref": "#/components/schemas/S0" } } } },
            "responses": { "200": { "description": "ok" } }
        } } }),
        json!({ "schemas": schemas }),
    );
    let started = Instant::now();
    let doc = parse_openapi(&source, &options());
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert!(info_titled(&doc, "POST /s").content.contains("- top: string"));
}

#[test]
fn many_parameters_are_bounded() {
    let parameters: Vec<Value> = (0..20_000)
        .map(|index| json!({ "name": format!("p{index}"), "in": "query" }))
        .collect();
    let source = spec(
        json!({ "/p": { "get": { "parameters": parameters, "responses": {} } } }),
        json!({}),
    );
    let started = Instant::now();
    let doc = parse_openapi(&source, &options());
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
    assert!(info_titled(&doc, "GET /p").content.contains("| p0 | query |"));
}

#[test]
fn large_valid_yaml_spec_is_indexed() {
    // About 4 MB, under the 5 MB spec cap, and more nodes than serde-saphyr's default budget.
    let mut source = String::from("openapi: 3.0.0\ninfo:\n  title: Big\n  version: '1'\npaths:\n");
    for index in 0..40_000 {
        source.push_str(&format!(
            "  /op/{index}:\n    get:\n      summary: Operation {index}\n      responses:\n        '200':\n          description: ok\n"
        ));
    }
    assert!((4_000_000..5_000_000).contains(&source.len()), "{}", source.len());

    assert_eq!(openapi_info(&source).expect("loads").title, "Big");
    let doc = parse_openapi(&source, &options());
    let infos: Vec<&Snippet> = doc
        .snippets
        .iter()
        .filter(|snippet| snippet.kind == SnippetKind::Info)
        .collect();
    assert_eq!(infos.len(), 2001);
    assert!(
        infos[2000].content.contains("38000 more operations were not indexed"),
        "{}",
        infos[2000].content
    );
}

#[test]
fn yaml_over_the_node_budget_says_too_large() {
    let source = format!("openapi: 3.0.0\nx: [{}1]\n", "1,".repeat(2_000_000));
    assert!(source.len() < 5_000_000);

    assert_eq!(
        openapi_info(&source).err().as_deref(),
        Some("spec is too large to index")
    );
}
