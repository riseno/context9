mod support;

use app::ingest::license;
use app::ingest::pipeline::{self, Refusal};
use app::models::{Document, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::ondemand::status::{self, Status};
use app::retrieval::{self, DEFAULT_SEARCH_LIMIT};
use app::workflows::IndexLibraryVersion;
use laravel::db;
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

/// GitHub reports pgvector's licence as `NOASSERTION`: its file says PostgreSQL, which is OSI
/// approved, for libraries an operator added and for on-demand ones alike.
#[laravel::test]
async fn a_postgresql_licence_file_fills_the_licence_of_either_origin(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let postgresql = "PostgreSQL License\n\nPermission to use, copy, modify, and distribute this software and its documentation for any purpose, without fee, and without a written agreement is hereby granted, provided that the above copyright notice and this paragraph and the following two paragraphs appear in all copies.\n";
    let repo = Repo::new(&[DOCS, ("LICENSE", postgresql)]);
    for origin in [LibraryOrigin::Operator, LibraryOrigin::OnDemand] {
        let (library, version) = library(&repo, origin).await?;

        app.workflow(IndexLibraryVersion::new(version.id))
            .await
            .assert_completed();

        let library = Library::find_or_fail(library.id).await?;
        assert_eq!(library.license.as_deref(), Some("PostgreSQL"), "{origin:?}");
        assert_eq!(library.state, LibraryState::Active, "{origin:?}");
        library.delete().await?;
    }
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

/// A library discovery added is registered as an operator's, yet no operator vouched for its licence.
#[laravel::test]
async fn a_discovered_library_is_held_to_the_licence_gate(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS]);
    let (library, version) = library(&repo, LibraryOrigin::Operator).await?;
    db::query!(
        "INSERT INTO catalogue_candidates (repo, registries, license, stars, sort_key, status, decided_at)
         VALUES ('acme/widget', '[]', 'MIT', 100, 1, 'queued', now())"
    )
    .insert()
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_failed_with("licence none is not an OSI-approved licence we index");

    assert_eq!(Library::find_or_fail(library.id).await?.state, LibraryState::Disallowed);
    Ok(())
}

/// Another version's run answers the licence too, as the library's lookups do.
#[laravel::test]
async fn another_version_of_a_withdrawn_library_fails_with_its_reason(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;
    let v1 = create!(LibraryVersion {
        library: &library,
        label: "v1",
        is_default: false,
    })
    .await?;
    let reason = "licence none is not an OSI-approved licence we index";
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_failed_with(reason);

    app.workflow(IndexLibraryVersion::new(v1.id))
        .await
        .assert_failed_with(reason);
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
    let first = create!(LibraryVersion::factory() { library: &git, generation: 0 }).await?;
    let refusal = |reason: &str, withdraw| {
        Some(Refusal {
            reason: reason.to_owned(),
            withdraw,
        })
    };
    assert_eq!(
        pipeline::licence_refusal(&git, false, &first, None, Some("MIT"), true),
        None,
        "the host's licence counts"
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, &first, Some("Apache-2.0"), None, true),
        None
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, &first, None, Some("BUSL-1.1"), true),
        refusal("licence BUSL-1.1 is not an OSI-approved licence we index", true)
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, &first, None, None, true),
        refusal("licence none is not an OSI-approved licence we index", true),
        "nothing names a licence and the host answered"
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, &first, None, None, false),
        refusal("the licence could not be confirmed", false),
        "a failed metadata call refuses nothing for good"
    );

    let served = create!(LibraryVersion::factory() { library: &git, label: "served", generation: 1 }).await?;
    assert_eq!(
        pipeline::licence_refusal(&git, false, &served, None, None, true),
        refusal("the licence could not be confirmed", false),
        "a licence not found again never withdraws what is served"
    );
    assert_eq!(
        pipeline::licence_refusal(&git, false, &served, None, Some("BUSL-1.1"), true),
        refusal("licence BUSL-1.1 is not an OSI-approved licence we index", true),
        "a licence the host names as not indexable does"
    );

    let other = create!(LibraryVersion::factory() { library: &git, label: "v1", is_default: false }).await?;
    assert_eq!(
        pipeline::licence_refusal(&git, false, &other, None, None, true),
        None,
        "the default run decides"
    );
    let llms_txt = create!(Library::factory() { origin: LibraryOrigin::OnDemand, kind: LibraryKind::Llmstxt }).await?;
    assert_eq!(
        pipeline::licence_refusal(&llms_txt, false, &first, None, None, true),
        None
    );
    let operator = Library::factory().create().await?;
    assert_eq!(
        pipeline::licence_refusal(&operator, false, &first, None, None, true),
        None
    );
    assert_eq!(
        pipeline::licence_refusal(&operator, true, &first, None, None, true),
        refusal("licence none is not an OSI-approved licence we index", true),
        "discovery added it, no operator did"
    );
    Ok(())
}

/// A scratch directory holding `files`, removed on drop.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn with(files: &[(&str, &str)]) -> Scratch {
        let dir = std::env::temp_dir()
            .join("context9-license")
            .join(laravel::str::ulid().to_string());
        for (path, text) in files {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn licence_files_under_their_usual_names_are_read() {
    let apache = "Apache License\nVersion 2.0, January 2004";
    let notice = "Copyright (c) 2026 Acme Corp. All rights reserved.";
    for (files, expected) in [
        (
            vec![("LICENSE-MIT", MIT), ("LICENSE-APACHE", apache)],
            Some("Apache-2.0"),
        ),
        (vec![("license", MIT)], Some("MIT")),
        (vec![("MIT-LICENSE", MIT)], Some("MIT")),
        (vec![("License.md", MIT)], Some("MIT")),
        (vec![("COPYING.txt", MIT)], Some("MIT")),
        (vec![("LICENCE-MIT", MIT)], Some("MIT")),
        (vec![("LICENSE", notice), ("LICENSE-THIRD-PARTY", MIT)], None),
        (vec![("docs/LICENSE", MIT)], None),
        (vec![("LICENSEE.md", MIT)], None),
    ] {
        let dir = Scratch::with(&files);
        assert_eq!(license::detect(&dir.0).as_deref(), expected, "{files:?}");
    }
    for (path, read) in [
        ("LICENSE-MIT", true),
        ("license", true),
        ("MIT-LICENSE.txt", true),
        ("COPYING", true),
        ("docs/LICENSE", false),
        ("LICENSES/MIT.txt", false),
        ("licensed.md", false),
    ] {
        assert_eq!(license::is_file(path), read, "{path}");
    }
}

#[laravel::test]
async fn a_lowercase_licence_file_is_checked_out_and_read(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS, ("license", MIT)]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let library = Library::find_or_fail(library.id).await?;
    assert_eq!(
        (library.state, library.license.as_deref()),
        (LibraryState::Active, Some("MIT"))
    );
    Ok(())
}

/// A served on-demand library whose licence file is `LICENSE-MIT`.
#[laravel::test]
async fn a_served_library_with_a_licence_mit_file_is_refreshed(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS, ("LICENSE-MIT", MIT)]);
    let (_, version) = library(&repo, LibraryOrigin::OnDemand).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    repo.advance(&[("docs/more.md", "# More\n\nMore about widgets and forms.\n")]);

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}

#[laravel::test]
async fn a_served_library_keeps_serving_when_its_licence_is_not_found(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[DOCS, ("LICENSE", MIT)]);
    let (library, version) = library(&repo, LibraryOrigin::OnDemand).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let documents = || {
        Document::query()
            .filter(Document::library_version_id.eq(version.id))
            .count()
    };
    let served = documents().await?;
    repo.advance(&[("LICENSE", "See the website for terms.")]);

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_failed_with("the licence could not be confirmed");
    assert_eq!(documents().await?, served, "nothing served is deleted");
    let library = Library::find_or_fail(library.id).await?;
    assert_eq!(
        (library.state, library.license.as_deref()),
        (LibraryState::Active, Some("MIT"))
    );
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}
