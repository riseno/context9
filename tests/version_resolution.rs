mod support;

use app::ingest::versions;
use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, VersionSource, VersionState};
use app::retrieval::{self, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET, VersionStatus};
use laravel::db::Vector;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;
use support::fake_embeddings;

/// A version of `/acme/demo` serving one snippet that names its label.
async fn version(library: &Library, label: &str, is_default: bool, generation: i32) -> laravel::Result<LibraryVersion> {
    let state = if generation > 0 {
        VersionState::Finalized
    } else {
        VersionState::Indexing
    };
    let version = create!(LibraryVersion::factory() {
        library,
        label,
        is_default,
        state,
        generation,
        total_snippets: 1,
        indexed_at: laravel::now(),
    })
    .await?;
    let staged = generation.max(1);
    let document = create!(Document::factory() {
        library_version: &version,
        generation: staged,
        path: "docs/routing.md",
    })
    .await?;
    create!(Snippet::factory() {
        library_version: &version,
        document: &document,
        generation: staged,
        title: format!("Routing in {label}"),
        content: format!("Routing in {label} maps paths to handlers."),
        embedding: Vector::from(vec![0.1; 768]),
    })
    .await?;
    Ok(version)
}

/// `/acme/demo` serving `latest` (the default), `v15.9.1` and `v15.4.3`.
async fn seed() -> laravel::Result<Library> {
    let library = create!(Library::factory() {
        slug: "/acme/demo",
        title: "Demo",
        state: LibraryState::Active,
    })
    .await?;
    version(&library, "latest", true, 1).await?;
    version(&library, "v15.9.1", false, 1).await?;
    version(&library, "v15.4.3", false, 1).await?;
    Ok(library)
}

async fn answer(library_id: &str, version: Option<&str>) -> laravel::Result<ContextAnswer> {
    let request = ContextRequest {
        library_id: library_id.parse().expect("library id"),
        query: "routing".to_owned(),
        language: None,
        version: version.map(str::to_owned),
    };
    match retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await? {
        ContextOutcome::Found(answer) => Ok(answer),
        ContextOutcome::NotFound | ContextOutcome::Busy => panic!("{library_id} not found"),
    }
}

fn from_version(answer: &ContextAnswer, label: &str) -> bool {
    answer
        .snippets
        .iter()
        .all(|snippet| snippet.title == format!("Routing in {label}"))
}

#[laravel::test]
async fn served_version_is_named_for_a_range(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let answer = answer("/acme/demo", Some("^15.4.3")).await?;

    assert_eq!(answer.served, "v15.9.1");
    assert_eq!(answer.note.as_deref(), Some("version ^15.4.3 resolved to v15.9.1"));
    assert_eq!(answer.status, VersionStatus::Resolved);
    assert!(from_version(&answer, "v15.9.1"), "{:?}", answer.snippets);

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=routing&version=%5E15.4.3&type=json")
        .await;
    response.assert_ok();
    assert_eq!(
        response.json()["version"],
        json!({ "libraryId": "/acme/demo", "requested": "^15.4.3", "served": "v15.9.1", "status": "resolved" })
    );
    Ok(())
}

#[laravel::test]
async fn exact_version_has_no_note(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let answer = answer("/acme/demo", Some("15.4.3")).await?;

    assert_eq!(answer.served, "v15.4.3");
    assert_eq!(answer.note, None);
    assert_eq!(answer.status, VersionStatus::Verified);
    assert!(from_version(&answer, "v15.4.3"));
    Ok(())
}

#[laravel::test]
async fn no_version_serves_the_default_verified(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let answer = answer("/acme/demo", None).await?;

    assert_eq!(answer.served, "latest");
    assert_eq!(answer.note, None);
    assert_eq!(answer.status, VersionStatus::Verified);
    Ok(())
}

#[laravel::test]
async fn missing_version_falls_back_with_the_old_note(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let answer = answer("/acme/demo", Some("v9")).await?;

    assert_eq!(answer.served, "latest");
    assert_eq!(
        answer.note.as_deref(),
        Some("version v9 is not indexed; showing latest")
    );
    assert_eq!(answer.status, VersionStatus::Fallback);
    assert!(from_version(&answer, "latest"));

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=routing&version=v9&type=json")
        .await;
    assert_eq!(response.json()["version"]["status"], "fallback");
    Ok(())
}

#[laravel::test]
async fn hostile_versions_fall_back_without_echoing_control_characters(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let long = format!("{}\u{0}", "x".repeat(10_000));
    let answer = answer("/acme/demo", Some(&long)).await?;

    assert_eq!(answer.served, "latest");
    let note = answer.note.expect("a note");
    assert!(note.len() < 200 && !note.contains('\u{0}'), "{note:.120}");
    Ok(())
}

#[laravel::test]
async fn version_in_the_id_and_the_parameter(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let ranged = answer("/acme/demo@^15", None).await?;
    assert_eq!(
        (ranged.served.as_str(), ranged.status),
        ("v15.9.1", VersionStatus::Resolved)
    );
    let exact = answer("/acme/demo/v15.4.3", None).await?;
    assert_eq!(
        (exact.served.as_str(), exact.status),
        ("v15.4.3", VersionStatus::Verified)
    );
    let both = answer("/acme/demo/v15.4.3", Some("^15")).await?;
    assert_eq!(both.served, "v15.9.1", "the parameter wins");
    Ok(())
}

#[laravel::test]
async fn unfinalized_versions_are_not_candidates(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let library = seed().await?;
    version(&library, "v16.0.0", false, 0).await?;

    for requested in ["v16.0.0", "^16"] {
        let answer = answer("/acme/demo", Some(requested)).await?;
        assert_eq!(answer.served, "latest", "{requested}");
        assert_eq!(answer.status, VersionStatus::Fallback);
    }
    let results = retrieval::resolve_libraries("demo", "routing", 10).await?;
    assert!(
        !results[0].versions.contains(&"v16.0.0".to_owned()),
        "{:?}",
        results[0].versions
    );
    Ok(())
}

#[laravel::test]
async fn the_longest_ref_name_can_be_asked_for_exactly(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let library = seed().await?;
    let label = format!("release/{}", "x".repeat(92));
    assert!(versions::is_ref_name(&label));
    assert!(
        !versions::is_ref_name(&format!("{label}x")),
        "no version is too long to ask for"
    );
    version(&library, &label, false, 1).await?;

    let exact = answer("/acme/demo", Some(&label)).await?;

    assert_eq!(
        (exact.served.as_str(), exact.status),
        (label.as_str(), VersionStatus::Verified)
    );
    Ok(())
}

#[laravel::test]
async fn without_a_served_default_the_newest_version_answers(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let library = create!(Library::factory() {
        slug: "/acme/demo",
        title: "Demo",
        state: LibraryState::Active,
    })
    .await?;
    version(&library, "latest", true, 0).await?;
    version(&library, "v1.0.0", false, 1).await?;
    version(&library, "v2.0.0", false, 1).await?;

    let unversioned = answer("/acme/demo", None).await?;
    let unmatched = answer("/acme/demo", Some("^3")).await?;

    assert_eq!(
        (unversioned.served.as_str(), unversioned.status),
        ("v2.0.0", VersionStatus::Fallback)
    );
    assert_eq!(
        unversioned.note.as_deref(),
        Some("latest is not indexed; showing v2.0.0")
    );
    assert!(from_version(&unversioned, "v2.0.0"));
    assert_eq!(unmatched.served, "v2.0.0");
    Ok(())
}

#[laravel::test]
async fn resolve_lists_versions_newest_first(_app: Application) -> laravel::Result<()> {
    let library = seed().await?;
    version(&library, "v9.0.0", false, 1).await?;
    version(&library, "main", false, 1).await?;

    let results = retrieval::resolve_libraries("demo", "routing", 10).await?;

    assert_eq!(results[0].versions, ["v15.9.1", "v15.4.3", "v9.0.0", "main"]);
    Ok(())
}

#[laravel::test]
async fn query_docs_names_the_served_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed().await?;

    let response = app
        .post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "query-docs",
                "arguments": { "libraryId": "/acme/demo", "query": "routing", "version": "^15.4.3" },
            },
        }))
        .await;

    response.assert_ok();
    let text = response.json()["result"]["content"][0]["text"].clone();
    assert!(
        text.as_str()
            .is_some_and(|text| text.starts_with("Note: version ^15.4.3 resolved to v15.9.1.\n\n")),
        "{text}"
    );
    Ok(())
}

/// `/acme/demo` with the version a `docs-v3` folder gives it.
async fn seed_folder_version() -> laravel::Result<()> {
    let library = seed().await?;
    let mut folder = version(&library, "v3", false, 1).await?;
    laravel::model::update!(folder {
        source: VersionSource::Folder,
        docs_folder: Some("docs-v3".to_owned()),
    })
    .await?;
    Ok(())
}

#[laravel::test]
async fn version_v3_resolves_the_folder_version(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_folder_version().await?;

    for (id, requested) in [("/acme/demo", Some("v3")), ("/acme/demo/v3", None)] {
        let answer = answer(id, requested).await?;

        assert_eq!(answer.served, "v3");
        assert_eq!(answer.status, VersionStatus::Verified);
        assert!(from_version(&answer, "v3"), "{:?}", answer.snippets);
    }
    Ok(())
}

#[laravel::test]
async fn an_unknown_version_still_falls_back_to_latest_with_a_note(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_folder_version().await?;

    let answer = answer("/acme/demo", Some("v2")).await?;

    assert_eq!(answer.served, "latest");
    assert_eq!(
        answer.note.as_deref(),
        Some("version v2 is not indexed; showing latest")
    );
    Ok(())
}
