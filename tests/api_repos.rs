mod support;

use app::config::ingest::Ingest;
use app::models::{Library, LibraryVersion};
use app::workflows::IndexLibraryVersion;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::workflow;
use serde_json::{Value, json};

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

async fn add(app: &Application, provider: &str, body: Value) -> TestResponse {
    app.post(format!("/api/v2/add/repo/{provider}"))
        .token(TOKEN)
        .json(body)
        .await
}

fn assert_error(response: &TestResponse, status: u16, code: &str) {
    response.assert_status(status);
    let body = response.json();
    assert_eq!(body["error"], code, "{body}");
    assert!(
        body["message"].as_str().is_some_and(|message| !message.is_empty()),
        "{body}"
    );
}

#[laravel::test]
async fn disabled_without_a_token_is_404(app: Application) {
    let workflows = workflow::fake();
    let response = app
        .post("/api/v2/add/repo/github")
        .token("anything")
        .json(json!({ "url": "https://github.com/acme/demo" }))
        .await;
    assert_error(&response, 404, "not_found");
    workflows.assert_nothing_started();
}

#[laravel::test(app = admin)]
async fn wrong_or_missing_token_is_401(app: Application) {
    let workflows = workflow::fake();
    let body = json!({ "url": "https://github.com/acme/demo" });
    let missing = app.post("/api/v2/add/repo/github").json(body.clone()).await;
    assert_error(&missing, 401, "unauthorized");
    let wrong = app
        .post("/api/v2/add/repo/github")
        .token("s3cret-operator-tokem")
        .json(body)
        .await;
    assert_error(&wrong, 401, "unauthorized");
    app.assert_database_empty("libraries").await;
    workflows.assert_nothing_started();
}

#[laravel::test(app = admin)]
async fn adds_and_queues(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let response = add(
        &app,
        "gitlab",
        json!({ "url": "https://gitlab.com/Acme/Demo", "ref": "v1.2" }),
    )
    .await;

    response.assert_status(202);
    assert_eq!(
        response.json(),
        json!({ "id": "/gitlab.com/acme~demo", "state": "queued" })
    );
    let library = Library::query().first_or_fail().await?;
    assert_eq!(library.repo_url, "https://gitlab.com/Acme/Demo");
    let version = LibraryVersion::query().first_or_fail().await?;
    assert_eq!(version.git_ref.as_deref(), Some("v1.2"));
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == version.id);
    assert_eq!(version.commit_sha, None, "nothing was cloned");

    let git = add(&app, "git", json!({ "url": "https://git.example.com/org/lib" })).await;
    git.assert_status(202);
    Ok(())
}

#[laravel::test(app = admin)]
async fn a_github_owner_named_websites_gets_a_host_qualified_id(app: Application) {
    let _workflows = workflow::fake();

    let response = add(&app, "github", json!({ "url": "https://github.com/websites/docs" })).await;

    response.assert_status(202);
    assert_eq!(response.json()["id"], "/github.com/websites~docs");
}

#[laravel::test(app = admin)]
async fn duplicate_is_409_and_hosts_do_not_share_ids(app: Application) {
    let _workflows = workflow::fake();
    add(&app, "github", json!({ "url": "https://github.com/acme/demo" }))
        .await
        .assert_status(202);
    let again = add(&app, "github", json!({ "url": "https://github.com/acme/demo" })).await;
    assert_error(&again, 409, "conflict");
    let gitlab = add(&app, "gitlab", json!({ "url": "https://gitlab.com/acme/demo" })).await;
    gitlab.assert_status(202);
    assert_eq!(gitlab.json()["id"], "/gitlab.com/acme~demo");
    let squat = add(&app, "git", json!({ "url": "https://git.example.com/acme/demo" })).await;
    assert_eq!(squat.json()["id"], "/git.example.com/acme~demo");
}

#[laravel::test(app = admin)]
async fn urls_git_would_read_differently_are_400(app: Application) {
    let workflows = workflow::fake();
    for url in [
        // WHATWG reads the `\` as a `/`, so the host checked is github.com; git and curl end
        // the user info at `\@` and connect to 127.0.0.1.
        "https://github.com\\@127.0.0.1:9/owner/name",
        "https://github.com\\owner/name",
        "https://user@github.com/owner/name",
        "https://github.com/owner/name?x=1",
    ] {
        let response = add(&app, "github", json!({ "url": url })).await;
        assert_error(&response, 400, "invalid_request");
    }
    app.assert_database_empty("libraries").await;
    workflows.assert_nothing_started();
}

#[laravel::test(app = admin)]
async fn provider_host_mismatch_is_400(app: Application) {
    let workflows = workflow::fake();
    for (provider, url) in [
        ("github", "https://gitlab.com/acme/demo"),
        ("gitlab", "https://github.com/acme/demo"),
        ("bitbucket", "https://bitbucket.org.evil.example/acme/demo"),
        ("svn", "https://github.com/acme/demo"),
    ] {
        let response = add(&app, provider, json!({ "url": url })).await;
        assert_error(&response, 400, "invalid_request");
    }
    workflows.assert_nothing_started();
}

#[laravel::test(app = admin_remote_only)]
async fn private_url_is_400(app: Application) {
    let _workflows = workflow::fake();
    let response = add(&app, "git", json!({ "url": "https://10.0.0.1/a/b" })).await;
    assert_error(&response, 400, "invalid_request");
    assert!(!response.text().contains("10.0.0.1"), "the request is not echoed");
    app.assert_database_empty("libraries").await;
}

#[laravel::test(app = admin)]
async fn non_https_is_400(app: Application) {
    let _workflows = workflow::fake();
    for url in [
        "http://github.com/acme/demo",
        "file:///tmp/repo.git",
        "git@github.com:acme/demo.git",
    ] {
        let response = add(&app, "git", json!({ "url": url })).await;
        assert_error(&response, 400, "invalid_request");
    }
}

#[laravel::test(app = admin)]
async fn invalid_body_is_400(app: Application) {
    let _workflows = workflow::fake();
    let marker = "<script>echo-me</script>";
    for body in [
        json!({}),
        json!({ "url": 3 }),
        json!({ "url": format!("https://github.com/acme/{marker}") }),
        json!({ "url": "https://github.com/acme" }),
        json!({ "url": "https://github.com/acme/demo", "ref": "--upload-pack=evil" }),
        json!([marker]),
    ] {
        let response = add(&app, "github", body.clone()).await;
        assert_error(&response, 400, "invalid_request");
        assert!(!response.text().contains("echo-me"), "{body}");
    }
    app.assert_database_empty("libraries").await;
}

#[laravel::test(app = admin)]
async fn eleventh_request_in_a_minute_is_429(app: Application) {
    let _workflows = workflow::fake();
    for _ in 0..10 {
        let response = add(&app, "svn", json!({ "url": "https://github.com/acme/demo" })).await;
        response.assert_status(400);
    }
    let limited = add(&app, "svn", json!({ "url": "https://github.com/acme/demo" })).await;
    assert_error(&limited, 429, "rate_limited");
}

#[laravel::test(app = admin)]
fn the_config_never_prints_the_token(_app: Application) {
    let printed = format!("{:?}", Ingest::current());
    assert!(printed.contains("admin_token"), "{printed}");
    assert!(!printed.contains(TOKEN), "{printed}");
}
