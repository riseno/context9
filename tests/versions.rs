mod support;

use std::io::Write;
use std::process::{Command, Stdio};

use app::ingest::versions::{self, VersionError};
use app::ingest::{git, pipeline, register, source};
use app::models::{Document, Library, LibraryKind, LibraryVersion, Snippet, VersionSource, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use support::fake_embeddings;
use support::git::Repo;

fn three_versions() -> Application {
    app::testing::configure().with_env("INGEST_MAX_VERSIONS", "3").create()
}

fn two_versions() -> Application {
    app::testing::configure().with_env("INGEST_MAX_VERSIONS", "2").create()
}

fn five_snippets() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_LIBRARY_SNIPPETS", "5")
        .create()
}

/// Three info snippets.
fn repo() -> Repo {
    Repo::new(&[(
        "docs/guide.md",
        "# Routing\n\nRoutes map paths to handlers in your app.\n\n# Middleware\n\nMiddleware wraps a handler with code that runs around it.\n\n# Caching\n\nThe cache keeps answers for a while so they are not computed again.\n",
    )])
}

async fn library_for(repo: &Repo) -> laravel::Result<(Library, LibraryVersion)> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    Ok((registered.library, registered.version))
}

async fn index(app: &Application, version_id: u64) {
    app.workflow(IndexLibraryVersion {
        library_version_id: version_id,
    })
    .await
    .assert_completed();
}

async fn snippets_of(version_id: u64) -> laravel::Result<u64> {
    Snippet::query()
        .filter(Snippet::library_version_id.eq(version_id))
        .count()
        .await
}

async fn documents_of(version_id: u64) -> laravel::Result<u64> {
    Document::query()
        .filter(Document::library_version_id.eq(version_id))
        .count()
        .await
}

#[test]
fn is_ref_name_table() {
    for name in ["v1.2.3", "release/1.x", "1.2", "main", "v2.0.0-rc.1", "feature_x"] {
        assert!(versions::is_ref_name(name), "{name}");
    }
    let long = "x".repeat(201);
    for name in [
        "--upload-pack=x",
        "-x",
        "/x",
        "a b",
        "a..b",
        "latest",
        "LATEST",
        "",
        long.as_str(),
        "x\n",
        "a;b",
    ] {
        assert!(!versions::is_ref_name(name), "{name:?}");
    }
    assert!(versions::is_ref_name(&"x".repeat(200)));
}

#[laravel::test]
async fn add_creates_a_queued_version(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    assert_eq!(latest.source, VersionSource::Default);

    let version = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("added");

    assert_eq!(version.label, "v1");
    assert_eq!(version.git_ref.as_deref(), Some("v1"));
    assert!(!version.is_default);
    assert_eq!(version.source, VersionSource::Operator);
    assert_eq!(version.state, VersionState::Queued);
    assert_eq!(version.generation, 0);
    assert!(matches!(
        versions::add(&library, "V1", VersionSource::Operator).await,
        Err(VersionError::Exists(_))
    ));
    assert!(matches!(
        versions::add(&library, "v404", VersionSource::Operator).await,
        Err(VersionError::Invalid(_))
    ));
    assert!(matches!(
        versions::add(&library, "--upload-pack=x", VersionSource::Operator).await,
        Err(VersionError::Invalid(_))
    ));
    assert_eq!(
        LibraryVersion::query()
            .filter(LibraryVersion::library_id.eq(library.id))
            .count()
            .await?,
        2
    );

    let website = create!(Library::factory() { kind: LibraryKind::Website }).await?;
    let error = versions::add(&website, "v1", VersionSource::Operator)
        .await
        .expect_err("not git");
    assert!(
        error.to_string().contains("only git libraries have versions"),
        "{error}"
    );
    Ok(())
}

#[laravel::test(app = three_versions)]
async fn version_cap_is_enforced(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    for tag in ["v1", "v2", "v3"] {
        repo.tag(tag);
    }
    let (library, _) = library_for(&repo).await?;

    versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    versions::add(&library, "v2", VersionSource::Operator)
        .await
        .expect("v2");
    assert!(matches!(
        versions::add(&library, "v3", VersionSource::Operator).await,
        Err(VersionError::TooMany(3))
    ));

    versions::remove(&library, "v1").await.expect("removed");
    versions::add(&library, "v3", VersionSource::Operator)
        .await
        .expect("room again");
    Ok(())
}

#[laravel::test]
async fn remove_deletes_documents_and_snippets_but_not_the_default(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    index(&app, v1.id).await;
    assert!(snippets_of(v1.id).await? > 0);

    versions::remove(&library, "V1").await.expect("removed");

    assert!(LibraryVersion::find(v1.id).await?.is_none());
    assert_eq!(snippets_of(v1.id).await?, 0);
    assert_eq!(documents_of(v1.id).await?, 0);
    assert!(matches!(
        versions::remove(&library, "latest").await,
        Err(VersionError::Invalid(_))
    ));
    assert!(LibraryVersion::find(latest.id).await?.is_some());
    assert!(matches!(
        versions::remove(&library, "v9").await,
        Err(VersionError::Invalid(_))
    ));
    Ok(())
}

fn tagged_repo() -> Repo {
    let repo = repo();
    for tag in ["v1.0.0", "v1.1.0", "v2.0.0", "v2.1.0-rc.1", "nightly", "latest"] {
        repo.tag(tag);
    }
    repo
}

#[laravel::test]
async fn discover_picks_newest_stable_semver_tags(_app: Application) -> laravel::Result<()> {
    let repo = tagged_repo();
    let (library, _) = library_for(&repo).await?;

    assert_eq!(versions::discover(&library, 2).await?, ["v2.0.0", "v1.1.0"]);

    versions::add(&library, "v2.0.0", VersionSource::Operator)
        .await
        .expect("added");
    assert_eq!(versions::discover(&library, 2).await?, ["v1.1.0", "v1.0.0"]);
    Ok(())
}

#[laravel::test(app = two_versions)]
async fn discover_stays_within_the_version_cap(_app: Application) -> laravel::Result<()> {
    let repo = tagged_repo();
    let (library, _) = library_for(&repo).await?;

    assert_eq!(versions::discover(&library, 3).await?, ["v2.0.0"]);
    Ok(())
}

#[laravel::test]
async fn list_tags_caps_the_count_and_drops_odd_names(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let head = repo.head();
    let mut update = Command::new("git")
        .args(["update-ref", "--stdin"])
        .current_dir(&repo.path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = String::new();
    for name in ["a+b", "latest", "-x"] {
        input.push_str(&format!("create refs/tags/{name} {head}\n"));
    }
    for index in 0..5100 {
        input.push_str(&format!("create refs/tags/t{index} {head}\n"));
    }
    update.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    assert!(update.wait().unwrap().success());

    let tags = git::list_tags(&repo.url()).await?;

    assert_eq!(tags.len(), 5000);
    assert!(tags.iter().all(|tag| versions::is_ref_name(tag)), "odd names dropped");
    Ok(())
}

#[laravel::test]
async fn failed_run_deletes_its_staged_generation_and_keeps_the_served_one(app: Application) -> laravel::Result<()> {
    let repo = repo();
    let (_, latest) = library_for(&repo).await?;
    {
        let _http = fake_embeddings();
        index(&app, latest.id).await;
    }
    let served = snippets_of(latest.id).await?;
    repo.advance(&[("docs/more.md", "# More\n\nAnother page about handlers and routes.\n")]);

    let _http = client::fake().with("*/embeddings", 500);
    let run = app
        .workflow(IndexLibraryVersion {
            library_version_id: latest.id,
        })
        .await;
    run.assert_retrying("embed");
    for _ in 0..2 {
        app.travel(2.minutes());
        run.advance().await;
    }
    run.assert_failed();

    let latest = LibraryVersion::find_or_fail(latest.id).await?;
    assert_eq!(latest.state, VersionState::Error);
    assert_eq!(latest.generation, 1);
    let staged = Document::query()
        .filter(Document::library_version_id.eq(latest.id) & Document::generation.gt(1))
        .count()
        .await?;
    assert_eq!(staged, 0, "the staged generation is deleted");
    assert_eq!(snippets_of(latest.id).await?, served);

    let _http = fake_embeddings();
    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("id"),
        query: "routing".to_owned(),
        language: None,
        version: None,
    };
    assert!(matches!(
        retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await?,
        ContextOutcome::Found(_)
    ));
    Ok(())
}

#[laravel::test(app = five_snippets)]
async fn library_snippet_cap_counts_every_version_and_generation(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    index(&app, latest.id).await;
    assert_eq!(snippets_of(latest.id).await?, 3);
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");

    app.workflow(IndexLibraryVersion {
        library_version_id: v1.id,
    })
    .await
    .assert_failed();

    let v1 = LibraryVersion::find_or_fail(v1.id).await?;
    assert_eq!(v1.state, VersionState::Error);
    assert_eq!(
        v1.error.as_deref(),
        Some("library would hold more than 5 snippets across its versions")
    );
    assert_eq!(documents_of(v1.id).await?, 0);
    assert_eq!(snippets_of(latest.id).await?, 3);
    assert_eq!(
        LibraryVersion::find_or_fail(latest.id).await?.state,
        VersionState::Finalized
    );
    Ok(())
}

#[laravel::test(app = five_snippets)]
async fn two_versions_staging_at_once_cannot_both_slip_under_the_cap(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    let (one, two) = (
        source::fetch(&library, &latest).await?,
        source::fetch(&library, &v1).await?,
    );

    let (first, second) = tokio::join!(
        pipeline::stage(&library, latest.id, &one, 1),
        pipeline::stage(&library, v1.id, &two, 1),
    );

    assert_eq!(
        [first.is_ok(), second.is_ok()].iter().filter(|ok| **ok).count(),
        1,
        "{first:?} {second:?}"
    );
    let failed = first.err().or(second.err()).expect("one failed");
    assert!(failed.to_string().contains("more than 5 snippets"), "{failed}");
    Ok(())
}

#[laravel::test]
async fn version_add_command_indexes_a_second_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    repo.advance(&[(
        "docs/guide.md",
        "# Queues\n\nQueues run jobs in the background for your app.\n",
    )]);
    let (_, latest) = library_for(&repo).await?;
    index(&app, latest.id).await;

    app.command("library:version:add acme/demo v1 --sync")
        .await
        .assert_successful()
        .assert_error_output_contains("Indexed 3 snippets");

    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("id"),
        query: "routing".to_owned(),
        language: None,
        version: Some("v1".to_owned()),
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await? else {
        panic!("v1 not found");
    };
    assert_eq!(answer.served, "v1");
    assert!(answer.snippets.iter().any(|snippet| snippet.title == "Routing"));

    app.command("library:version:add acme/missing v1").await.assert_failed();
    app.command("library:version:remove acme/demo v1")
        .await
        .assert_successful();
    Ok(())
}

#[laravel::test]
async fn version_commands_reject_non_git_libraries(app: Application) -> laravel::Result<()> {
    create!(Library::factory() {
        slug: "/websites/docs.example.com",
        kind: LibraryKind::Website,
    })
    .await?;

    app.command("library:version:add /websites/docs.example.com v1")
        .await
        .assert_failed()
        .assert_error_output_contains("only git libraries have versions");
    app.command("library:version:discover /websites/docs.example.com")
        .await
        .assert_failed()
        .assert_error_output_contains("only git libraries have versions");
    Ok(())
}
