mod support;

use app::ingest::pipeline;
use app::models::{Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::ondemand::status::{self, Status};
use app::retrieval::{self, DEFAULT_SEARCH_LIMIT};
use app::workflows::IndexLibraryVersion;
use laravel::model::create;
use laravel::testing::prelude::*;
use support::git::Repo;
use support::{MIT, fake_embeddings};

const DOCS: (&str, &str) = (
    "docs/guide.md",
    "# Guide\n\nWidgets render forms from a schema in your app.\n\n```js\nwidget.render(schema);\n```\n",
);

async fn library(repo: &Repo, origin: LibraryOrigin) -> laravel::Result<(Library, LibraryVersion)> {
    let library = create!(Library {
        slug: "/acme/widget",
        title: "widget",
        description: "",
        repo_url: repo.url(),
        origin,
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true,
    })
    .await?;
    Ok((library, version))
}

#[laravel::test]
async fn on_demand_mit_repo_indexes(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS, ("LICENSE", MIT)]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.generation, 1);
    let library = Library::find_or_fail(library.id).await?;
    assert_eq!(
        (library.state, library.license.as_deref()),
        (LibraryState::Active, Some("MIT"))
    );
    Ok(())
}

#[laravel::test]
async fn on_demand_repo_without_a_licence_is_disallowed(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_failed_with("licence none is not an OSI-approved licence we index");

    assert_eq!(Library::find_or_fail(library.id).await?.state, LibraryState::Disallowed);
    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!((version.generation, version.state), (0, VersionState::Error));
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Rejected {
            reason: "licence none is not an OSI-approved licence we index".to_owned()
        })
    );
    assert!(
        retrieval::resolve_libraries("widget", "forms", DEFAULT_SEARCH_LIMIT)
            .await?
            .is_empty()
    );
    let staged = app::models::Document::query()
        .filter(app::models::Document::library_version_id.eq(version.id))
        .count()
        .await?;
    assert_eq!(staged, 0, "nothing staged is left");
    Ok(())
}

#[laravel::test]
async fn on_demand_proprietary_text_is_rejected(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS, ("LICENSE", "Copyright (c) 2026 Acme Corp. All rights reserved.")]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_failed_with("licence none is not an OSI-approved licence we index");
    assert_eq!(Library::find_or_fail(library.id).await?.state, LibraryState::Disallowed);
    Ok(())
}

#[laravel::test]
async fn operator_origin_without_a_licence_still_indexes(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS]);
    let (library, version) = library(&repo, LibraryOrigin::Operator).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.generation, 1);
    assert_eq!(Library::find_or_fail(library.id).await?.state, LibraryState::Active);
    Ok(())
}

#[laravel::test]
async fn host_licence_is_used_when_the_file_is_missing(_app: Application) -> laravel::Result<()> {
    let git = create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
    assert_eq!(
        pipeline::licence_refusal(&git, true, None, Some("MIT")),
        None,
        "the host's licence counts"
    );
    assert_eq!(pipeline::licence_refusal(&git, true, Some("Apache-2.0"), None), None);
    assert_eq!(
        pipeline::licence_refusal(&git, true, None, Some("BUSL-1.1")).as_deref(),
        Some("licence BUSL-1.1 is not an OSI-approved licence we index")
    );
    assert_eq!(
        pipeline::licence_refusal(&git, true, None, None).as_deref(),
        Some("licence none is not an OSI-approved licence we index")
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, None, None),
        None,
        "the default run decides"
    );

    let llms_txt = create!(Library::factory() { origin: LibraryOrigin::OnDemand, kind: LibraryKind::Llmstxt }).await?;
    assert_eq!(pipeline::licence_refusal(&llms_txt, true, None, None), None);
    let operator = Library::factory().create().await?;
    assert_eq!(pipeline::licence_refusal(&operator, true, None, None), None);
    Ok(())
}
