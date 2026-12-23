mod support;

use app::ingest::refresh::CheckFailed;
use app::ingest::{register, versions};
use app::models::{Library, LibraryKind, LibraryVersion, VersionSource};
use app::workflows::IndexLibraryVersion;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::workflow;
use serde_json::{Value, json};
use support::fake_embeddings;
use support::git::Repo;

const TOKEN: &str = "s3cret-operator-token";

fn admin() -> Application {
    app::testing::configure().with_env("INGEST_ADMIN_TOKEN", TOKEN).create()
}

fn admin_remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ADMIN_TOKEN", TOKEN)
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

async fn refresh(app: &Application, body: Value) -> TestResponse {
    app.post("/api/v2/refresh").token(TOKEN).json(body).await
}

fn assert_error(response: &TestResponse, status: u16, code: &str) {
    response.assert_status(status);
    assert_eq!(response.json()["error"], code, "{}", response.json());
}

fn repo() -> Repo {
    Repo::new(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide explains how routes reach their handlers.\n",
    )])
}

async fn indexed(app: &Application, repo: &Repo) -> laravel::Result<(Library, LibraryVersion)> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    Ok((registered.library, registered.version))
}

#[laravel::test]
async fn disabled_without_a_token_is_404(app: Application) {
    let response = app
        .post("/api/v2/refresh")
        .token("anything")
        .json(json!({ "libraryId": "/acme/demo" }))
        .await;
    assert_error(&response, 404, "not_found");
}

#[laravel::test(app = admin)]
async fn wrong_or_missing_token_is_401(app: Application) {
    let body = json!({ "libraryId": "/acme/demo" });
    let missing = app.post("/api/v2/refresh").json(body.clone()).await;
    assert_error(&missing, 401, "unauthorized");
    let wrong = app
        .post("/api/v2/refresh")
        .token("s3cret-operator-tokem")
        .json(body)
        .await;
    assert_error(&wrong, 401, "unauthorized");
}

#[laravel::test(app = admin)]
async fn refreshes_a_library_and_reports_counts(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (_, latest) = indexed(&app, &repo).await?;
    repo.advance(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide now explains how middleware wraps handlers.\n",
    )]);
    let workflows = workflow::fake();

    let response = refresh(&app, json!({ "libraryId": "/acme/demo" })).await;

    response.assert_status(202);
    assert_eq!(response.json(), json!({ "checked": 1, "started": 1, "failed": 0 }));
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == latest.id && !run.force);
    Ok(())
}

#[laravel::test(app = admin)]
async fn force_starts_even_when_unchanged(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (_, latest) = indexed(&app, &repo).await?;
    let workflows = workflow::fake();

    let unchanged = refresh(&app, json!({ "libraryId": "/acme/demo" })).await;
    assert_eq!(unchanged.json(), json!({ "checked": 1, "started": 0, "failed": 0 }));
    let forced = refresh(&app, json!({ "libraryId": "/acme/demo", "force": true })).await;

    forced.assert_status(202);
    assert_eq!(forced.json(), json!({ "checked": 1, "started": 1, "failed": 0 }));
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == latest.id && run.force);
    Ok(())
}

#[laravel::test(app = admin)]
async fn one_version_by_label(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    let (library, _) = indexed(&app, &repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    app.workflow(IndexLibraryVersion::new(v1.id)).await.assert_completed();
    let workflows = workflow::fake();

    let response = refresh(
        &app,
        json!({ "libraryId": "/acme/demo", "version": "v1", "force": true }),
    )
    .await;

    assert_eq!(response.json(), json!({ "checked": 1, "started": 1, "failed": 0 }));
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == v1.id);
    let missing = refresh(&app, json!({ "libraryId": "/acme/demo", "version": "v9" })).await;
    assert_error(&missing, 404, "version_not_found");
    Ok(())
}

#[laravel::test(app = admin)]
async fn a_check_that_fails_is_reported(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (mut library, _) = indexed(&app, &repo).await?;
    update!(library {
        repo_url: format!("{}-gone", repo.url())
    })
    .await?;

    let response = refresh(&app, json!({ "libraryId": "/acme/demo" })).await;

    assert_eq!(response.json(), json!({ "checked": 1, "started": 0, "failed": 1 }));
    response.assert_reported::<CheckFailed>();
    Ok(())
}

#[laravel::test(app = admin)]
async fn unknown_library_is_404(app: Application) {
    let response = refresh(&app, json!({ "libraryId": "/acme/missing" })).await;
    assert_error(&response, 404, "library_not_found");
}

#[laravel::test(app = admin)]
async fn invalid_library_id_is_400(app: Application) {
    let response = refresh(&app, json!({ "libraryId": "acme" })).await;
    assert_error(&response, 400, "invalid_library_id");
    let missing = refresh(&app, json!({ "version": "v1" })).await;
    assert_error(&missing, 400, "invalid_request");
}

#[laravel::test(app = admin_remote_only)]
async fn body_with_a_url_is_ignored_not_fetched(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let workflows = workflow::fake();
    let library = create!(Library {
        slug: "/llmstxt/docs.test",
        kind: LibraryKind::Llmstxt,
        title: "llms",
        description: "",
        repo_url: "https://docs.test/llms.txt",
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        generation: 1,
    })
    .await?;

    let response = refresh(
        &app,
        json!({ "libraryId": "/llmstxt/docs.test", "url": "http://169.254.169.254/latest/meta-data" }),
    )
    .await;

    assert_eq!(response.json(), json!({ "checked": 1, "started": 1, "failed": 0 }));
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    http.assert_sent_count(0);
    Ok(())
}

#[laravel::test(app = admin)]
async fn eleventh_request_in_a_minute_is_429(app: Application) {
    for _ in 0..10 {
        let response = refresh(&app, json!({ "libraryId": "/acme/missing" })).await;
        response.assert_status(404);
    }
    let limited = refresh(&app, json!({ "libraryId": "/acme/missing" })).await;
    assert_error(&limited, 429, "rate_limited");
}
