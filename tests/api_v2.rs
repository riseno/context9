mod support;

use std::collections::BTreeSet;

use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use context9_core::{NOT_FOUND_TEXT, format_context};
use laravel::db::Vector;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_ai::Embedder;
use serde_json::Value;
use support::fake_embeddings;

/// An active `/acme/demo` serving one code and one info snippet about routing.
async fn seed() -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/demo",
        title: "Demo",
        default_branch: "main",
        stars: 120,
        trust_score: 8.0,
        state: LibraryState::Active,
    })
    .await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 2,
        indexed_at: laravel::now(),
    })
    .await?;
    let document = create!(Document::factory() {
        library_version: &version,
        generation: 1,
        path: "docs/routing.md",
        title: "Routing",
    })
    .await?;
    for (kind, content, language) in [
        (SnippetKind::Code, "route.get(\"/\", home);", Some("rust")),
        (SnippetKind::Info, "Routing maps paths to handlers in your app.", None),
    ] {
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 1,
            kind,
            title: "Routing",
            description: "Define a route.",
            language: language.map(str::to_owned),
            code: (kind == SnippetKind::Code).then(|| content.to_owned()),
            content,
            source_url: "https://github.com/acme/demo/blob/abc/docs/routing.md#routing",
            embedding: Vector::from(vec![0.1; 768]),
        })
        .await?;
    }
    Ok(())
}

/// Every key path in `value`; arrays contribute their first element's keys.
fn key_paths(value: &Value, prefix: &str, paths: &mut BTreeSet<String>) {
    match value {
        Value::Object(object) => {
            for (key, child) in object {
                let path = format!("{prefix}.{key}");
                key_paths(child, &path, paths);
                paths.insert(path);
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                key_paths(first, &format!("{prefix}[]"), paths);
            }
        }
        _ => {}
    }
}

fn keys_of(value: &Value) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    key_paths(value, "", &mut paths);
    paths
}

fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/contract/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("fixture")).expect("fixture JSON")
}

#[laravel::test]
async fn search_returns_contract_shape(app: Application) -> laravel::Result<()> {
    seed().await?;

    let response = app.get("/api/v2/libs/search?libraryName=demo&query=routing").await;

    response.assert_ok();
    let body = response.json();
    // context9 has no benchmark scores, and upstream's client treats the key as optional.
    let mut expected = keys_of(&fixture("libs_search.json"));
    expected.remove(".results[].benchmarkScore");
    assert_eq!(keys_of(&body), expected);
    assert_eq!(body["results"][0]["id"], "/acme/demo");
    assert_eq!(body["results"][0]["trustScore"], 8.0);
    assert_eq!(body["searchFilterApplied"], false);
    Ok(())
}

#[laravel::test]
async fn context_defaults_to_text(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let response = app.get("/api/v2/context?libraryId=/acme/demo&query=routing").await;

    response
        .assert_ok()
        .assert_header_contains("content-type", "text/plain");
    let embedder = app.resolve::<Embedder>().await;
    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("id"),
        query: "routing".to_owned(),
        language: None,
        version: None,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, &embedder, DEFAULT_TOKEN_BUDGET).await?
    else {
        panic!("not found");
    };
    assert_eq!(answer.snippets.len(), 2);
    assert_eq!(response.text(), format_context(&answer.snippets, None));
    Ok(())
}

#[laravel::test]
async fn context_json_matches_fixture_keys(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=routing&type=json")
        .await;

    response.assert_ok();
    let body = response.json();
    assert_eq!(keys_of(&body), keys_of(&fixture("context.json")));
    assert_eq!(body["libraryId"], "/acme/demo");
    assert_eq!(
        body["codeSnippets"][0]["codeList"][0]["code"],
        "route.get(\"/\", home);"
    );
    assert_eq!(body["codeSnippets"][0]["sourceFile"], "docs/routing.md");
    let ranks = [&body["codeSnippets"][0]["rank"], &body["infoSnippets"][0]["rank"]];
    assert_eq!(
        BTreeSet::from(ranks.map(|rank| rank.as_u64())),
        BTreeSet::from([Some(1), Some(2)])
    );
    Ok(())
}

#[laravel::test]
async fn context_unknown_library_is_404_with_error_body(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();

    let response = app.get("/api/v2/context?libraryId=/acme/missing&query=routing").await;

    response.assert_not_found();
    assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_404.json")));
    assert_eq!(response.json()["error"], "library_not_found");
    assert_eq!(response.json()["message"], NOT_FOUND_TEXT);
    Ok(())
}

#[laravel::test]
async fn blank_and_missing_params_are_400(app: Application) -> laravel::Result<()> {
    let cases = [
        (
            "/api/v2/libs/search?libraryName=demo&query=%20",
            "validation_error",
            "query must not be empty",
        ),
        (
            "/api/v2/libs/search?query=routing",
            "validation_error",
            "libraryName must not be empty",
        ),
        (
            "/api/v2/libs/search?libraryName=&query=routing",
            "validation_error",
            "libraryName must not be empty",
        ),
        (
            "/api/v2/context?libraryId=%20&query=routing",
            "validation_error",
            "libraryId must not be empty",
        ),
        (
            "/api/v2/context?libraryId=/acme/demo&query=",
            "validation_error",
            "query must not be empty",
        ),
        (
            "/api/v2/context?libraryId=not-an-id&query=routing",
            "invalid_library_id",
            "Invalid library ID \"not-an-id\". Use the form /owner/repo or /owner/repo/version.",
        ),
    ];
    for (url, code, message) in cases {
        let response = app.get(url).await;
        response.assert_bad_request();
        assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_400.json")), "{url}");
        assert_eq!(response.json()["error"], code, "{url}");
        assert_eq!(response.json()["message"], message, "{url}");
    }
    Ok(())
}

#[laravel::test]
async fn version_fallback_adds_note_header(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let text = app.get("/api/v2/context?libraryId=/acme/demo/v9&query=routing").await;
    let json = app
        .get("/api/v2/context?libraryId=/acme/demo&version=v9&query=routing&type=json")
        .await;

    assert!(
        text.text()
            .starts_with("Note: version v9 is not indexed; showing latest.\n\n### Routing"),
        "{}",
        text.text()
    );
    assert_eq!(
        json.json()["version"],
        serde_json::json!({ "libraryId": "/acme/demo", "requested": "v9", "served": "latest", "status": "fallback" })
    );
    Ok(())
}

#[laravel::test]
async fn throttles_after_60_requests(app: Application) -> laravel::Result<()> {
    for _ in 0..60 {
        app.get("/api/v2/libs/search?libraryName=demo&query=routing")
            .await
            .assert_ok();
    }

    let response = app.get("/api/v2/context?libraryId=/acme/demo&query=routing").await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(keys_of(&response.json()), keys_of(&fixture("error_429.json")));
    assert_eq!(response.json()["error"], "rate_limited");
    Ok(())
}
