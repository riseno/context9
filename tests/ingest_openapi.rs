mod support;

use app::models::{Library, LibraryKind, LibraryVersion, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::http::client::{self, FakeResponse};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel_ai::Embedder;
use support::fake_embeddings;

fn petstore() -> String {
    std::fs::read_to_string(format!(
        "{}/crates/context9-parser/tests/golden/petstore.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn json_body(body: impl Into<String>) -> FakeResponse {
    client::response()
        .header("content-type", "application/json")
        .body(body.into())
}

async fn openapi_version(slug: &str, url: &str) -> laravel::Result<LibraryVersion> {
    let library = create!(Library {
        slug,
        kind: LibraryKind::Openapi,
        title: "api",
        description: "",
        repo_url: url
    })
    .await?;
    create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await
}

/// Runs the index workflow, which must fail, and returns the version's error.
async fn failure(app: &Application, version: &LibraryVersion) -> laravel::Result<String> {
    app.workflow(IndexLibraryVersion {
        library_version_id: version.id,
    })
    .await
    .assert_failed();
    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.state, VersionState::Error);
    Ok(version.error.expect("error"))
}

#[laravel::test]
async fn indexes_an_openapi_spec(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings().with("api.test/openapi.json", json_body(petstore()));

    app.command("library:add --kind openapi https://api.test/openapi.json --sync")
        .await
        .assert_successful();

    let version = LibraryVersion::query().first_or_fail().await?;
    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    assert_eq!(version.commit_sha.as_deref().map(str::len), Some(64));
    app.assert_database_has(
        "documents",
        json!({ "path": "api.test/openapi.json", "kind": "openapi" }),
    )
    .await;
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.slug, "/openapi/api.test-openapi.json");
    assert_eq!(library.title, "Petstore");
    assert_eq!(library.description, "A sample API that manages the pets in a store.");
    assert_eq!(library.license, None);

    let embedder = app.resolve::<Embedder>().await;
    let request = ContextRequest {
        library_id: "/openapi/api.test-openapi.json".parse().expect("id"),
        query: "list pets".to_owned(),
        language: None,
        version: None,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, &embedder, DEFAULT_TOKEN_BUDGET).await?
    else {
        panic!("not found");
    };
    let list = answer
        .snippets
        .iter()
        .find(|snippet| snippet.title == "GET /pets")
        .expect("GET /pets");
    assert_eq!(list.source_url, "https://api.test/openapi.json");
    Ok(())
}

fn small_spec_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_SPEC_BYTES", "1000")
        .create()
}

#[laravel::test(app = small_spec_cap)]
async fn spec_over_the_cap_fails(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("api.test/openapi.json", json_body(petstore()));
    let version = openapi_version("/openapi/api.test-openapi.json", "https://api.test/openapi.json").await?;
    let error = failure(&app, &version).await?;
    assert!(error.contains("larger than 1000 bytes"), "{error}");
    Ok(())
}

#[laravel::test]
async fn swagger_2_fails_the_run_with_a_clear_message(app: Application) -> laravel::Result<()> {
    let swagger = r#"{"swagger": "2.0", "info": {"title": "Old", "version": "1"}, "paths": {}}"#;
    let _http = client::fake().with("api.test/swagger.json", json_body(swagger));
    let version = openapi_version("/openapi/api.test-swagger.json", "https://api.test/swagger.json").await?;
    assert_eq!(failure(&app, &version).await?, "only OpenAPI 3.x is supported");
    Ok(())
}

fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

#[laravel::test(app = remote_only)]
async fn private_host_is_refused(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let version = openapi_version("/openapi/10.0.0.1-openapi.json", "https://10.0.0.1/openapi.json").await?;
    let error = failure(&app, &version).await?;
    assert!(error.contains("private or local"), "{error}");
    http.assert_sent_count(0);
    Ok(())
}

fn small_file_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_FILE_BYTES", "1000")
        .create()
}

#[laravel::test(app = small_file_cap)]
async fn spec_cap_applies_instead_of_the_file_cap(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings().with("api.test/openapi.json", json_body(petstore()));
    let version = openapi_version("/openapi/api.test-openapi.json", "https://api.test/openapi.json").await?;
    app.workflow(IndexLibraryVersion {
        library_version_id: version.id,
    })
    .await
    .assert_completed();
    Ok(())
}

#[laravel::test]
async fn nul_bytes_and_a_long_title_do_not_fail_the_spec(app: Application) -> laravel::Result<()> {
    let spec = serde_json::json!({
        "openapi": "3.0.0",
        "info": { "title": "T".repeat(300), "version": "1", "description": "An API \u{0} described" },
        "paths": { "/pets\u{0}": { "get": {
            "summary": "List \u{0} pets",
            "description": "Lists the pets in the store, with a NUL \u{0} in the middle.",
            "responses": { "200": { "description": "ok \u{0}" } }
        } } }
    });
    let _http = fake_embeddings().with("api.test/nul.json", json_body(spec.to_string()));
    let version = openapi_version("/openapi/api.test-nul.json", "https://api.test/nul.json").await?;

    app.workflow(IndexLibraryVersion {
        library_version_id: version.id,
    })
    .await
    .assert_completed();

    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.title.chars().count(), 200);
    assert!(!library.description.contains('\0'));
    Ok(())
}
