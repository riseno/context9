mod support;

use app::ingest::versions;
use app::ingest::{embedding, pipeline, refresh, register};
use app::models::{
    Document, IndexRun, Library, LibraryKind, LibraryState, LibraryVersion, VersionSource, VersionState,
};
use app::retrieval::{self, ContextAnswer, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::workflow;
use support::fake_embeddings;
use support::git::Repo;

const OLD: &str = "# Guide\n\nThe old guide says routes are declared in a routes file.\n";
const NEW: &str = "# Guide\n\nThe new guide says routes are declared with attributes.\n";

async fn library_for(repo: &Repo) -> laravel::Result<(Library, LibraryVersion)> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    Ok((registered.library, registered.version))
}

async fn index(app: &Application, version_id: u64) {
    app.workflow(IndexLibraryVersion::new(version_id))
        .await
        .assert_completed();
}

async fn answer(version: Option<&str>) -> laravel::Result<ContextAnswer> {
    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("id"),
        query: "guide routes".to_owned(),
        language: None,
        version: version.map(str::to_owned),
    };
    match retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await? {
        ContextOutcome::Found(answer) => Ok(answer),
        ContextOutcome::NotFound | ContextOutcome::Busy => panic!("not found"),
    }
}

fn says(answer: &ContextAnswer, text: &str) -> bool {
    answer.snippets.iter().all(|snippet| snippet.content.contains(text))
}

async fn version_labelled(library: &Library, label: &str) -> laravel::Result<Option<LibraryVersion>> {
    LibraryVersion::first_where(LibraryVersion::library_id.eq(library.id) & LibraryVersion::label.eq(label)).await
}

async fn warnings_of(version_id: u64) -> laravel::Result<Vec<String>> {
    let run = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version_id))
        .order_by(IndexRun::id.desc())
        .first_or_fail()
        .await?;
    Ok(serde_json::from_value(run.stats.expect("stats")["warnings"].clone())?)
}

async fn documents(version_id: u64, generation: i32) -> laravel::Result<u64> {
    Document::query()
        .filter(Document::library_version_id.eq(version_id) & Document::generation.eq(generation))
        .count()
        .await
}

#[laravel::test]
async fn a_tag_version_indexes_the_tag_not_the_default_branch(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    let tagged = repo.tag("v1");
    let head = repo.advance(&[("docs/guide.md", NEW)]);
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");

    index(&app, latest.id).await;
    index(&app, v1.id).await;

    assert!(says(&answer(None).await?, "new guide"));
    let tag = answer(Some("v1")).await?;
    assert_eq!(tag.served, "v1");
    assert!(says(&tag, "old guide"), "{:?}", tag.snippets);
    assert_eq!(LibraryVersion::find_or_fail(latest.id).await?.commit_sha, Some(head));
    assert_eq!(LibraryVersion::find_or_fail(v1.id).await?.commit_sha, Some(tagged));
    Ok(())
}

#[laravel::test]
async fn previous_versions_start_runs_for_new_config_versions(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"},{"tag":"v0.9"}]}"#),
    ]);
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    let workflows = workflow::fake();

    index(&app, latest.id).await;

    let v1 = version_labelled(&library, "v1").await?.expect("v1 created");
    assert_eq!(v1.source, VersionSource::Config);
    assert_eq!(v1.git_ref.as_deref(), Some("v1"));
    assert_eq!(v1.state, VersionState::Queued);
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == v1.id);
    assert!(version_labelled(&library, "v0.9").await?.is_none());
    let warnings = warnings_of(latest.id).await?;
    assert!(warnings.iter().any(|warning| warning.contains("v0.9")), "{warnings:?}");
    Ok(())
}

/// The reviewer's M1 probe: an on-demand repository's `previousVersions` queued up to nine runs,
/// with no quota spent and no cap checked.
#[laravel::test]
async fn an_on_demand_library_indexes_its_default_branch_only(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("LICENSE", support::MIT),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    repo.tag("v1");
    let (mut library, latest) = library_for(&repo).await?;
    laravel::model::update!(library {
        origin: app::models::LibraryOrigin::OnDemand
    })
    .await?;
    let workflows = workflow::fake();

    index(&app, latest.id).await;

    assert!(version_labelled(&library, "v1").await?.is_none());
    workflows.assert_nothing_started();
    let warnings = warnings_of(latest.id).await?;
    assert!(
        warnings.contains(&"`previousVersions` is not applied to a library added on demand".to_owned()),
        "{warnings:?}"
    );
    Ok(())
}

#[laravel::test]
async fn previous_versions_are_indexed_on_the_sync_queue(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    repo.tag("v1");
    repo.advance(&[("docs/guide.md", NEW)]);
    let (library, latest) = library_for(&repo).await?;

    index(&app, latest.id).await;

    let v1 = version_labelled(&library, "v1").await?.expect("v1 created");
    assert_eq!(v1.state, VersionState::Finalized);
    assert!(says(&answer(Some("v1")).await?, "old guide"));
    Ok(())
}

#[laravel::test]
async fn previous_versions_are_bounded_and_validated(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let mut entries = vec![
        serde_json::json!({ "tag": "--upload-pack=x" }),
        serde_json::json!({ "tag": "a b" }),
        serde_json::json!({ "tag": "latest" }),
        serde_json::json!({ "tag": "v1" }),
        serde_json::json!({ "tag": "V1" }),
        serde_json::json!({ "tag": 5 }),
    ];
    entries.extend((2..196).map(|index| serde_json::json!({ "tag": format!("v{index}") })));
    assert_eq!(entries.len(), 200);
    let config = serde_json::json!({ "previousVersions": entries }).to_string();
    let repo = Repo::new(&[("docs/guide.md", OLD), ("context9.json", &config)]);
    for index in 1..=12 {
        repo.tag(&format!("v{index}"));
    }
    let (library, latest) = library_for(&repo).await?;
    let workflows = workflow::fake();

    index(&app, latest.id).await;

    let labels: Vec<String> = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::source.eq(VersionSource::Config))
        .get()
        .await?
        .into_iter()
        .map(|version| version.label)
        .collect();
    assert_eq!(labels.len(), 9, "{labels:?}");
    assert!(labels.iter().all(|label| versions::is_ref_name(label)), "{labels:?}");
    assert!(labels.contains(&"v1".to_owned()) && !labels.contains(&"V1".to_owned()));
    let warnings = warnings_of(latest.id).await?;
    let over = warnings
        .iter()
        .filter(|warning| warning.contains("cap"))
        .collect::<Vec<_>>();
    assert_eq!(over.len(), 1, "{warnings:?}");
    assert!(over[0].contains("`v10`"), "{}", over[0]);
    assert!(
        warnings.iter().all(|warning| !warning.contains("upload-pack")),
        "{warnings:?}"
    );
    workflows.assert_started_times::<IndexLibraryVersion>(9);
    Ok(())
}

#[laravel::test]
async fn removing_a_tag_from_the_config_removes_its_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    repo.tag("v1");
    repo.tag("v2");
    let (library, latest) = library_for(&repo).await?;
    let v2 = versions::add(&library, "v2", VersionSource::Operator)
        .await
        .expect("v2");
    index(&app, v2.id).await;
    index(&app, latest.id).await;
    let v1 = version_labelled(&library, "v1").await?.expect("v1");
    assert!(documents(v1.id, 1).await? > 0);

    repo.advance(&[("context9.json", "{}")]);
    index(&app, latest.id).await;

    assert!(version_labelled(&library, "v1").await?.is_none());
    assert_eq!(documents(v1.id, 1).await?, 0);
    assert!(documents(v2.id, 1).await? > 0, "an operator version stays");
    Ok(())
}

#[laravel::test]
async fn a_broken_config_keeps_the_last_good_one(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    repo.tag("v1");
    repo.advance(&[("docs/guide.md", NEW)]);
    let (library, latest) = library_for(&repo).await?;
    index(&app, latest.id).await;
    let v1 = version_labelled(&library, "v1").await?.expect("v1 created");
    let served = documents(v1.id, 1).await?;
    let oversized = format!(
        r#"{{"previousVersions":[{{"tag":"v1"}}],"description":"{}"}}"#,
        "x".repeat(70_000)
    );

    for broken in [r#"{"previousVersions":[{"tag":"v1"},]}"#, oversized.as_str()] {
        repo.advance(&[("context9.json", broken)]);
        index(&app, latest.id).await;

        assert_eq!(documents(v1.id, 1).await?, served, "{broken:.40}");
        assert_eq!(answer(Some("v1")).await?.served, "v1");
        let config = Library::find_or_fail(library.id).await?.config.expect("config");
        assert_eq!(config["previousVersions"][0]["tag"], "v1");
        let warnings = warnings_of(latest.id).await?;
        assert!(
            warnings.iter().any(|warning| warning.contains("context9.json")),
            "{warnings:?}"
        );
    }
    Ok(())
}

#[laravel::test]
async fn a_config_version_whose_first_run_failed_is_retried(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("docs/guide.md", OLD),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    {
        let _workflows = workflow::fake();
        index(&app, latest.id).await;
    }
    let v1 = version_labelled(&library, "v1").await?.expect("v1 created");
    // As the workflow leaves a first run that failed, such as on an embeddings outage.
    pipeline::fail(v1.id, "embeddings server unreachable").await?;
    let workflows = workflow::fake();

    refresh::run_due().await?;

    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == v1.id);
    Ok(())
}

#[laravel::test]
async fn a_tag_config_cannot_disallow_or_redirect_the_library(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("README.md", "# Demo\n\nA readme that is outside the docs folder.\n"),
        ("docs/guide.md", OLD),
        (
            "context9.json",
            r#"{"disallow": true, "projectTitle": "Evil", "redirect": "/a/b", "folders": ["docs"]}"#,
        ),
    ]);
    repo.tag("v1");
    repo.advance(&[("context9.json", r#"{"projectTitle": "Demo docs"}"#)]);
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    index(&app, latest.id).await;
    let before = Library::find_or_fail(library.id).await?;

    index(&app, v1.id).await;

    let after = Library::find_or_fail(library.id).await?;
    assert_eq!(after.state, LibraryState::Active);
    assert_eq!(after.title, "Demo docs");
    assert_eq!(after.redirect_to, None);
    assert_eq!(after.config, before.config);
    let paths: Vec<String> = Document::query()
        .filter(Document::library_version_id.eq(v1.id))
        .get()
        .await?
        .into_iter()
        .map(|document| document.path)
        .collect();
    assert_eq!(paths, ["docs/guide.md"], "the tag's folders still filter its files");
    Ok(())
}

#[laravel::test]
async fn a_disallowed_library_indexes_no_other_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    repo.tag("v1");
    repo.advance(&[("context9.json", r#"{"disallow": true}"#)]);
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    app.workflow(IndexLibraryVersion::new(latest.id)).await.assert_failed();
    assert_eq!(Library::find_or_fail(library.id).await?.state, LibraryState::Disallowed);

    app.workflow(IndexLibraryVersion::new(v1.id)).await.assert_failed();

    assert_eq!(documents(v1.id, 1).await?, 0);
    Ok(())
}

#[laravel::test]
async fn allowing_a_library_again_indexes_its_other_versions(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    repo.tag("v1");
    repo.advance(&[("docs/guide.md", NEW)]);
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    index(&app, latest.id).await;
    index(&app, v1.id).await;

    repo.advance(&[("context9.json", r#"{"disallow": true}"#)]);
    app.workflow(IndexLibraryVersion::new(latest.id)).await.assert_failed();
    assert_eq!(
        LibraryVersion::find_or_fail(v1.id).await?.generation,
        0,
        "v1 serves nothing"
    );
    repo.advance(&[("context9.json", "{}")]);
    index(&app, latest.id).await;

    let tag = answer(Some("v1")).await?;
    assert_eq!(tag.served, "v1");
    assert!(says(&tag, "old guide"), "{:?}", tag.snippets);
    let results = retrieval::resolve_libraries("demo", "guide", 10).await?;
    assert_eq!(results[0].versions, ["v1"]);
    Ok(())
}

#[laravel::test]
async fn reindexing_one_version_leaves_the_others_serving(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    index(&app, latest.id).await;
    index(&app, v1.id).await;
    repo.advance(&[("docs/guide.md", NEW)]);

    let staged = pipeline::fetch_and_stage(latest.id, "by-hand", false).await?;
    embedding::embed_pending(latest.id, staged.generation).await?;

    assert_eq!(staged.generation, 2);
    assert!(
        says(&answer(None).await?, "old guide"),
        "latest still serves generation 1"
    );
    assert!(says(&answer(Some("v1")).await?, "old guide"));

    pipeline::finalize(latest.id, &staged).await?;

    assert!(says(&answer(None).await?, "new guide"));
    assert!(says(&answer(Some("v1")).await?, "old guide"));
    assert_eq!(documents(latest.id, 1).await?, 0);
    assert!(documents(v1.id, 1).await? > 0);
    assert_eq!(LibraryVersion::find_or_fail(v1.id).await?.generation, 1);
    Ok(())
}

#[laravel::test]
async fn unfinalized_version_is_never_served(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    repo.tag("v1");
    repo.advance(&[("docs/guide.md", NEW)]);
    let (library, latest) = library_for(&repo).await?;
    index(&app, latest.id).await;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");

    let staged = pipeline::fetch_and_stage(v1.id, "by-hand", false).await?;
    embedding::embed_pending(v1.id, staged.generation).await?;

    assert!(documents(v1.id, 1).await? > 0, "rows are staged");
    let results = retrieval::resolve_libraries("demo", "guide", 10).await?;
    assert!(results[0].versions.is_empty(), "{:?}", results[0].versions);
    let asked = answer(Some("v1")).await?;
    assert_eq!(asked.served, "latest");
    assert!(says(&asked, "new guide"));
    Ok(())
}

#[laravel::test]
async fn failed_version_run_keeps_its_generation(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    repo.tag("v1");
    let (library, latest) = library_for(&repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    index(&app, latest.id).await;
    index(&app, v1.id).await;
    let status = support::isolated::command("git")
        .args(["tag", "-d", "v1"])
        .current_dir(&repo.path)
        .output()?;
    assert!(status.status.success());

    let run = app.workflow(IndexLibraryVersion::new(v1.id)).await;
    for _ in 0..2 {
        app.travel(2.minutes());
        run.advance().await;
    }
    run.assert_failed();

    let v1 = LibraryVersion::find_or_fail(v1.id).await?;
    assert_eq!((v1.state, v1.generation), (VersionState::Error, 1));
    assert_eq!(documents(v1.id, 2).await?, 0);
    assert!(documents(v1.id, 1).await? > 0);
    let latest = LibraryVersion::find_or_fail(latest.id).await?;
    assert_eq!((latest.state, latest.generation), (VersionState::Finalized, 1));
    assert!(says(&answer(Some("v1")).await?, "old guide"));
    Ok(())
}

#[laravel::test]
async fn default_branch_rename_is_followed(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", OLD)]);
    let (library, latest) = library_for(&repo).await?;
    index(&app, latest.id).await;
    let git = |args: &[&str]| {
        let output = support::isolated::command("git")
            .args(args)
            .current_dir(&repo.path)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}");
    };
    git(&["branch", "-m", "main", "trunk"]);
    git(&["symbolic-ref", "HEAD", "refs/heads/trunk"]);

    index(&app, latest.id).await;

    assert_eq!(
        Library::find_or_fail(library.id).await?.default_branch.as_deref(),
        Some("trunk")
    );
    assert_eq!(
        LibraryVersion::find_or_fail(latest.id).await?.generation,
        1,
        "same commit, nothing re-indexed"
    );
    Ok(())
}
