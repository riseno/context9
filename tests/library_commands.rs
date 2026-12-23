mod support;

use app::ingest::register::{self, RegisterError};
use app::models::{Library, LibraryKind, LibraryVersion, VersionState};
use laravel::testing::prelude::*;
use laravel::workflow::{RunId, Started};
use support::fake_embeddings;
use support::git::Repo;

#[test]
fn slugs_for_every_kind() {
    let slug = |kind, target| register::slug_for(kind, target).expect(target);

    assert_eq!(slug(LibraryKind::Git, "Acme/Demo"), "/acme/demo");
    assert_eq!(slug(LibraryKind::Git, "https://github.com/Acme/Demo.git"), "/acme/demo");
    assert_eq!(
        slug(LibraryKind::Llmstxt, "https://Docs.Example.com/llms.txt"),
        "/llmstxt/docs.example.com"
    );
    assert_eq!(
        slug(LibraryKind::Website, "https://docs.example.com/guide/"),
        "/websites/docs.example.com-guide"
    );
    assert_eq!(
        slug(LibraryKind::Openapi, "https://api.example.com/v1/openapi.json"),
        "/openapi/api.example.com-v1-openapi.json"
    );
    assert_eq!(
        slug(LibraryKind::Website, &format!("https://a.test/{}", "x".repeat(300))).len(),
        110
    );

    for (kind, target) in [
        (LibraryKind::Llmstxt, "http://docs.example.com/llms.txt"),
        (LibraryKind::Website, "docs.example.com"),
        (LibraryKind::Openapi, "https://"),
        (LibraryKind::Git, "nonsense"),
    ] {
        assert!(
            matches!(register::slug_for(kind, target), Err(RegisterError::Invalid(_))),
            "{target}"
        );
    }
}

#[test]
fn normalize_slug_accepts_case_and_a_missing_slash() {
    for input in ["Acme/Demo", "/Acme/Demo", "/acme/demo"] {
        assert_eq!(register::normalize_slug(input).expect(input), "/acme/demo");
    }
    for input in ["nonsense", "/acme/demo/v1", ""] {
        assert!(
            matches!(register::normalize_slug(input), Err(RegisterError::Invalid(_))),
            "{input}"
        );
    }
}

#[test]
fn a_sync_index_with_a_run_in_progress_is_an_error() {
    let id: RunId = "0198c3a0-7d6e-7c41-9a55-2f1f6f2f7a10".parse().unwrap();

    let error = register::ensure_started(Started::Existing(id), true).expect_err("existing");
    assert!(error.to_string().contains("already in progress"), "{error}");
    assert!(register::ensure_started(Started::Existing(id), false).is_ok());
    assert!(register::ensure_started(Started::New(id), true).is_ok());
}

#[laravel::test]
async fn register_creates_the_library_and_its_default_version(_app: Application) -> laravel::Result<()> {
    let target = "https://docs.example.com/guide/";
    let registered = register::register(LibraryKind::Website, target, None, None)
        .await
        .expect("registered");

    assert_eq!(registered.library.slug, "/websites/docs.example.com-guide");
    assert_eq!(registered.library.kind, LibraryKind::Website);
    assert_eq!(registered.library.repo_url, target);
    assert_eq!(registered.version.label, "latest");
    assert!(registered.version.is_default);
    assert!(matches!(
        register::register(LibraryKind::Website, target, None, None).await,
        Err(RegisterError::Exists(slug)) if slug == "/websites/docs.example.com-guide"
    ));
    assert!(matches!(
        register::register(
            LibraryKind::Llmstxt,
            "https://docs.example.com/llms.txt",
            Some("main"),
            None
        )
        .await,
        Err(RegisterError::Invalid(_))
    ));
    Ok(())
}

#[laravel::test]
async fn reindex_and_remove_accept_any_form_of_the_slug(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[(
        "docs/a.md",
        "# A\n\nThe demo library routes requests to handlers in your app.\n",
    )]);

    app.command(&format!("library:add Acme/Demo --url {} --sync", repo.url()))
        .await
        .assert_successful();
    app.command("library:reindex acme/demo --sync")
        .await
        .assert_successful();
    assert_eq!(
        LibraryVersion::query().first_or_fail().await?.state,
        VersionState::Finalized
    );
    app.command("library:remove /Acme/Demo").await.assert_successful();
    app.assert_database_empty("libraries").await;
    Ok(())
}

#[laravel::test]
async fn add_takes_a_kind_and_rejects_git_options_for_other_kinds(app: Application) {
    let _http = laravel::http::client::fake();
    app.command("library:add --kind website https://docs.example.com/guide/")
        .await
        .assert_successful()
        .assert_error_output_contains("Added /websites/docs.example.com-guide.");
    let library = Library::query().first_or_fail().await.unwrap();
    assert_eq!(library.kind, LibraryKind::Website);
    app.command("library:add --kind llmstxt https://docs.example.com/llms.txt --ref main")
        .await
        .assert_failed();
    app.command("library:add --kind nonsense https://docs.example.com/")
        .await
        .assert_failed();
}
