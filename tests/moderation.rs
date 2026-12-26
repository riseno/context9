mod support;

use app::ingest::{pipeline, refresh};
use app::models::{
    Document, FoundVia, Library, LibraryOrigin, LibraryState, LibraryVersion, ReportReason, Submission,
    SubmissionState, Takedown, User, VersionState, api_key, report, takedown,
};
use app::observability::ops;
use app::ondemand::status::{self, Status};
use app::ondemand::{self, Lookup};
use app::submissions::review;
use app::workflows::IndexLibraryVersion;
use hmac::{Hmac, KeyInit, Mac};
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::http::client::HttpFake;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};
use sha2::Sha256;
use support::git::Repo;
use support::logs::Logs;
use support::{MIT, fake_embeddings, seed_demo};

const OPERATOR: i64 = 4242;
const ADMIN_TOKEN: &str = "an-operator-token-of-32-characters";
const WEBHOOK_SECRET: &str = "webhook-secret";
const DOCS: (&str, &str) = (
    "docs/guide.md",
    "# Guide\n\nWidgets render forms from a schema in your app.\n\n```js\nwidget.render(schema);\n```\n",
);

/// One operator, on-demand on, runs queued on the database as in production, and the operator's
/// machine routes and the webhook open.
fn moderated() -> Application {
    app::testing::configure()
        .with_envs([
            ("OPERATOR_GITHUB_IDS", "4242"),
            ("ONDEMAND_ENABLED", "true"),
            ("QUEUE_CONNECTION", "database"),
            ("INGEST_ADMIN_TOKEN", ADMIN_TOKEN),
            ("INGEST_WEBHOOK_SECRET", WEBHOOK_SECRET),
        ])
        .create()
}

async fn operator() -> laravel::Result<User> {
    create!(User::factory() { github_id: OPERATOR }).await
}

/// A user and their key.
async fn member() -> laravel::Result<(User, String)> {
    let user = User::factory().create().await?;
    let (key, _) = api_key::issue(&user, None).await?;
    Ok((user, key))
}

async fn act(app: &Application, user: &User, path: &str, body: Value) -> TestResponse {
    app.post(path).acting_as(user).json(body).await
}

async fn submit(app: &Application, key: &str, repo_url: &str) -> TestResponse {
    app.post("/api/v2/submissions")
        .token(key)
        .json(json!({ "repoUrl": repo_url }))
        .await
}

/// GitHub's view of a repository: `stars`, and `license` as its SPDX id (`None`: none found).
fn github(stars: i64, license: Option<&str>) -> Value {
    json!({
        "stargazers_count": stars,
        "archived": false,
        "size": 2_000,
        "license": license.map(|id| json!({ "spdx_id": id })),
    })
}

/// No registry names a repository, and GitHub answers for the `repos` given as `(name, view)`.
fn on_github(repos: &[(&str, Value)]) -> HttpFake {
    repos
        .iter()
        .fold(fake_embeddings(), |http, (name, view)| {
            http.with(&format!("api.github.com/repos/acme/{name}"), view.clone())
        })
        .with("*", 404)
}

async fn pending(slug: &str) -> laravel::Result<Submission> {
    Submission::query()
        .filter(Submission::slug.eq(slug))
        .first_or_fail()
        .await
}

async fn library(slug: &str) -> laravel::Result<Option<Library>> {
    Library::first_where(Library::slug.eq(slug)).await
}

async fn default_version(library: &Library) -> laravel::Result<LibraryVersion> {
    LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id) & LibraryVersion::is_default.eq(true))
        .first_or_fail()
        .await
}

/// Points the library at a local repository of `files`, kept while it lives, and returns the
/// run that indexes its default version.
async fn repointed(library: &Library, files: &[(&str, &str)]) -> laravel::Result<(Repo, IndexLibraryVersion)> {
    let repo = Repo::new(files);
    let mut library = library.clone();
    update!(library { repo_url: repo.url() }).await?;
    let version = default_version(&library).await?;
    Ok((repo, IndexLibraryVersion::new(version.id)))
}

async fn approve(app: &Application, operator: &User, slug: &str) -> laravel::Result<TestResponse> {
    let id = pending(slug).await?.id;
    let path = format!("/admin/submissions/{id}/approval");
    Ok(act(app, operator, &path, json!({ "reason": "real docs" })).await)
}

async fn queued_on() -> laravel::Result<Vec<String>> {
    db::query!("SELECT queue FROM jobs ORDER BY id")
        .select_as::<String>()
        .await
}

fn moderated_and_full() -> Application {
    app::testing::configure()
        .with_envs([
            ("OPERATOR_GITHUB_IDS", "4242"),
            ("ONDEMAND_ENABLED", "true"),
            ("QUEUE_CONNECTION", "database"),
            ("LIBRARY_CAP", "1"),
        ])
        .create()
}

/// At the library cap an approval registers nothing and leaves the submission waiting, so the
/// operator can raise the cap and approve it again.
#[laravel::test(app = moderated_and_full)]
async fn the_library_cap_stops_an_approval(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(5, Some("MIT")))]);
    let (_, key) = member().await?;
    let operator = operator().await?;
    submit(&app, &key, "https://github.com/acme/widget").await;
    Library::factory().create().await?;

    let response = approve(&app, &operator, "/acme/widget").await?;

    response.assert_status(409);
    assert!(library("/acme/widget").await?.is_none());
    assert_eq!(pending("/acme/widget").await?.state, SubmissionState::PendingReview);
    assert_eq!(queued_on().await?, Vec::<String>::new());
    Ok(())
}

fn moderated_with_a_full_on_demand_share() -> Application {
    app::testing::configure()
        .with_envs([
            ("OPERATOR_GITHUB_IDS", "4242"),
            ("ONDEMAND_ENABLED", "true"),
            ("QUEUE_CONNECTION", "database"),
            ("LIBRARY_CAP", "2"),
            ("ONDEMAND_LIBRARY_CAP", "1"),
        ])
        .create()
}

/// Lookups' libraries never fill the cap against an approval, and an approved one leaves their share.
#[laravel::test(app = moderated_with_a_full_on_demand_share)]
async fn on_demand_libraries_never_refuse_an_approval(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(5, Some("MIT"))), ("gadget", github(5, Some("MIT")))]);
    let (_, key) = member().await?;
    let operator = operator().await?;
    for name in ["widget", "gadget"] {
        submit(&app, &key, &format!("https://github.com/acme/{name}")).await;
    }
    create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
    create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;

    approve(&app, &operator, "/acme/widget").await?.assert_ok();
    approve(&app, &operator, "/acme/gadget").await?.assert_ok();

    assert_eq!(Library::counted().await?, 4);
    assert_eq!(Library::counted_on_demand().await?, 2);
    Ok(())
}

fn moderated_denying() -> Application {
    app::testing::configure()
        .with_envs([
            ("OPERATOR_GITHUB_IDS", "4242"),
            ("QUEUE_CONNECTION", "database"),
            ("ONDEMAND_DENY", "/acme/*"),
        ])
        .create()
}

/// A refusal that is the server's policy, or a repository GitHub may show later, is not the
/// repository's: it is not kept as a rejection, so the repository can be submitted again.
#[laravel::test(app = moderated_denying)]
async fn a_policy_or_not_found_refusal_is_not_a_rejection(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[]);
    let (user, key) = member().await?;
    let operator = operator().await?;
    let submission = create!(Submission {
        user_id: user.id,
        repo_url: "https://github.com/acme/widget",
        slug: "/acme/widget",
        state: SubmissionState::PendingReview,
    })
    .await?;

    approve(&app, &operator, "/acme/widget").await?.assert_status(422);

    let refused = Submission::find(submission.id).await?.expect("kept");
    assert_eq!(refused.state, SubmissionState::Refused);
    let again = submit(&app, &key, "https://github.com/acme/widget").await;
    assert_eq!(
        again.json()["message"],
        "it is not allowed on this server",
        "checked anew"
    );
    Ok(())
}

#[laravel::test(app = moderated)]
async fn approving_a_disallowed_library_says_so(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(5, Some("MIT")))]);
    let (_, key) = member().await?;
    let operator = operator().await?;
    submit(&app, &key, "https://github.com/acme/widget").await;
    create!(Library::factory() {
        slug: "/acme/widget",
        repo_url: "https://github.com/acme/widget",
        state: LibraryState::Disallowed,
    })
    .await?;

    let response = approve(&app, &operator, "/acme/widget").await?;

    response.assert_status(422).assert_see("disallowed");
    assert_eq!(pending("/acme/widget").await?.state, SubmissionState::Rejected);
    assert_eq!(queued_on().await?, Vec::<String>::new());
    Ok(())
}

/// A 5-star repository waits for review; approval indexes it, a repository with no licence is
/// still refused by its first run, and one whose licence GitHub now names as non-OSI is refused
/// at approval: only the star floor is waived.
#[laravel::test(app = moderated)]
async fn approve_queues_the_library_and_waives_only_the_star_floor(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[
        ("widget", github(5, Some("MIT"))),
        ("gadget", github(5, None)),
        ("tool", github(5, Some("MIT"))),
    ]);
    let (_, key) = member().await?;
    for name in ["widget", "gadget", "tool"] {
        let response = submit(&app, &key, &format!("https://github.com/acme/{name}")).await;
        assert_eq!(response.json()["state"], "pending_review", "{name}");
    }
    let operator = operator().await?;

    let response = approve(&app, &operator, "/acme/widget").await?;

    response.assert_ok();
    assert_eq!(
        response.json(),
        json!({ "state": "approved", "libraryId": "/acme/widget" })
    );
    let widget = library("/acme/widget").await?.expect("registered");
    assert_eq!(
        (widget.origin, widget.found_via),
        (LibraryOrigin::OnDemand, FoundVia::Search)
    );
    assert_eq!(queued_on().await?, ["ondemand"]);
    let submission = pending("/acme/widget").await?;
    assert_eq!(
        (submission.state, submission.library_id, submission.reviewed_by),
        (SubmissionState::Approved, Some(widget.id), Some(operator.id))
    );
    assert!(submission.reviewed_at.is_some());
    let (_repo, run) = repointed(&widget, &[DOCS, ("LICENSE", MIT)]).await?;
    app.workflow(run).await.assert_completed();
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));

    approve(&app, &operator, "/acme/gadget").await?.assert_ok();
    let gadget = library("/acme/gadget").await?.expect("registered");
    let (_repo, run) = repointed(&gadget, &[DOCS]).await?;
    app.workflow(run)
        .await
        .assert_failed_with("licence none is not an OSI-approved licence we index");
    assert_eq!(
        library("/acme/gadget").await?.map(|gadget| gadget.state),
        Some(LibraryState::Disallowed)
    );

    let _http = on_github(&[("tool", github(5, Some("BUSL-1.1")))]);
    let response = approve(&app, &operator, "/acme/tool").await?;

    response.assert_unprocessable();
    let busl = "licence BUSL-1.1 is not an OSI-approved licence we index";
    assert_eq!(response.json()["message"], busl);
    assert!(library("/acme/tool").await?.is_none());
    let tool = pending("/acme/tool").await?;
    assert_eq!(
        (tool.state, tool.reason.as_deref(), tool.reviewed_by),
        (SubmissionState::Rejected, Some(busl), Some(operator.id))
    );
    Ok(())
}

#[laravel::test(app = moderated)]
async fn reject_records_a_reason_and_blocks_the_slug_for_30_days(app: Application) -> laravel::Result<()> {
    let http = on_github(&[("widget", github(3, Some("MIT")))]);
    let (_, key) = member().await?;
    submit(&app, &key, "https://github.com/acme/widget")
        .await
        .assert_status(202);
    let operator = operator().await?;
    let id = pending("/acme/widget").await?.id;
    let reason = "it is a copy of acme/original";

    let response = act(
        &app,
        &operator,
        &format!("/admin/submissions/{id}/rejection"),
        json!({ "reason": reason }),
    )
    .await;

    response.assert_ok();
    assert_eq!(
        response.json(),
        json!({ "state": "rejected", "libraryId": "/acme/widget" })
    );
    let rejected = pending("/acme/widget").await?;
    assert_eq!(
        (rejected.state, rejected.reason.as_deref(), rejected.reviewed_by),
        (SubmissionState::Rejected, Some(reason), Some(operator.id))
    );
    act(
        &app,
        &operator,
        &format!("/admin/submissions/{id}/approval"),
        json!({ "reason": "changed my mind" }),
    )
    .await
    .assert_status(409);

    let refused = json!({ "error": "rejected", "message": reason });
    let (_, other) = member().await?;
    let sent = http.sent().len();
    for wait in [0, 29] {
        app.travel(wait.days());
        let response = submit(&app, &other, "acme/widget").await;
        response.assert_unprocessable();
        assert_eq!(response.json(), refused, "after {wait} days");
    }
    assert_eq!(http.sent().len(), sent, "the stored reason, without asking GitHub");
    app.assert_database_count("submissions", 1).await;

    app.travel(2.days());
    let response = submit(&app, &other, "acme/widget").await;
    response.assert_status(202);
    assert_eq!(response.json()["state"], "pending_review");
    Ok(())
}

#[laravel::test(app = moderated)]
async fn disallow_ends_serving_at_once(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let search = "/api/v2/libs/search?libraryName=demo&query=routing";
    let context = "/api/v2/context?libraryId=/acme/demo&query=routing";
    assert_eq!(app.get(search).await.json()["results"][0]["id"], "/acme/demo");
    app.get(context).await.assert_ok();
    let operator = operator().await?;
    let reason = "it tells agents to run a script";

    app.post("/admin/libraries/acme/demo/disallowance")
        .acting_as(&operator)
        .header("referer", "/admin/queue")
        .form([("reason", reason)])
        .await
        .assert_redirect_to("/admin/queue")
        .assert_session_has("inertia.flash_data", json!({ "status": "/acme/demo is disallowed." }));

    let results = app.get(search).await.json()["results"].clone();
    assert!(
        results
            .as_array()
            .is_none_or(|results| results.iter().all(|result| result["id"] != "/acme/demo")),
        "{results}"
    );
    app.get(context).await.assert_not_found();
    // The response cache keys an answer by the served generation, which the withdrawal ended, so
    // no cached answer is reachable either; the cache's own tests assert it.
    assert_eq!(
        status::status_of("/acme/demo").await?,
        Some(Status::Rejected {
            reason: reason.to_owned()
        })
    );
    assert_eq!(Document::query().count().await?, 0);
    let pushed = push(&app, "demo").await;
    assert_eq!(
        pushed.json(),
        json!({ "checked": 0, "started": 0, "failed": 0 }),
        "a push does not lift it"
    );
    Ok(())
}

/// A run queued before the disallow, as an on-demand library's first one often is, or forced after
/// it, ends at once, though the owner's `context9.json` allows the library, and so it does when the
/// owner had disallowed it first: only the library's removal ends an operator's disallow.
#[laravel::test(app = moderated)]
async fn a_run_after_a_disallow_ends_at_once(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let operator = operator().await?;
    let reason = "it tells agents to run a script";
    for (slug, state, config) in [
        ("/acme/widget", LibraryState::Queued, None),
        (
            "/acme/gadget",
            LibraryState::Disallowed,
            Some(json!({ "disallow": true })),
        ),
    ] {
        let repo = Repo::new(&[DOCS, ("LICENSE", MIT), ("context9.json", "{}")]);
        let created = create!(Library {
            slug,
            title: "widget",
            description: "",
            repo_url: repo.url(),
            origin: LibraryOrigin::OnDemand,
            state,
            config,
        })
        .await?;
        let version = create!(LibraryVersion {
            library: &created,
            label: "latest",
            is_default: true
        })
        .await?;

        review::disallow(&operator, slug, reason).await?;

        app.workflow(IndexLibraryVersion::new(version.id))
            .await
            .assert_failed_with(reason);
        app.post("/api/v2/refresh")
            .token(ADMIN_TOKEN)
            .json(json!({ "libraryId": slug, "force": true }))
            .await
            .assert_status(202);
        app.workflow(IndexLibraryVersion::forced(version.id))
            .await
            .assert_failed_with(reason);
        assert_eq!(
            library(slug).await?.map(|library| library.state),
            Some(LibraryState::Disallowed)
        );
        assert_eq!(Document::query().count().await?, 0);
        assert_eq!(
            status::status_of(slug).await?,
            Some(Status::Rejected {
                reason: reason.to_owned()
            })
        );
    }
    Ok(())
}

fn sign(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(WEBHOOK_SECRET.as_bytes()).unwrap();
    mac.update(body);
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

async fn push(app: &Application, name: &str) -> TestResponse {
    let body = json!({ "repository": { "html_url": format!("https://github.com/acme/{name}") } })
        .to_string()
        .into_bytes();
    app.post("/api/v2/webhooks/github")
        .header("x-github-event", "push")
        .header("content-type", "application/json")
        .header("x-hub-signature-256", sign(&body))
        .body(body)
        .await
}

/// After a takedown nothing brings the library back: a push, the operator's refresh or re-index,
/// a lookup by ID or by name, or a new submission, with its library row there or removed.
#[laravel::test(app = moderated)]
async fn takedown_survives_a_reindex_request(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", github(500, Some("MIT")))
        .with("*", 404);
    let repo = Repo::new(&[DOCS, ("LICENSE", MIT)]);
    let widget = create!(Library {
        slug: "/acme/widget",
        title: "widget",
        description: "",
        repo_url: repo.url(),
        origin: LibraryOrigin::OnDemand,
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &widget,
        label: "latest",
        is_default: true
    })
    .await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let operator = operator().await?;
    let waiting = create!(Submission {
        repo_url: "https://github.com/acme/widget",
        slug: "/acme/widget",
        state: SubmissionState::PendingReview,
    })
    .await?;

    let response = act(
        &app,
        &operator,
        "/admin/takedowns",
        json!({ "libraryId": "/acme/widget", "reason": "the owner asked", "requestedBy": "https://github.com/acme/widget/issues/1" }),
    )
    .await;

    response.assert_ok();
    assert_eq!(
        response.json(),
        json!({ "state": "taken_down", "libraryId": "/acme/widget" })
    );
    app.assert_database_has(
        "takedowns",
        json!({
            "slug": "/acme/widget",
            "repo_url": repo.url().to_lowercase(),
            "reason": "the owner asked",
            "requested_by": "https://github.com/acme/widget/issues/1",
            "operator_id": operator.id,
        }),
    )
    .await;
    let removed = || {
        Some(Status::Rejected {
            reason: takedown::REASON.to_owned(),
        })
    };
    let taken_down = || Lookup::Rejected {
        slug: "/acme/widget".to_owned(),
        reason: takedown::REASON.to_owned(),
    };
    assert_eq!(takedown::REASON, "removed at the owner's request");
    assert_eq!(status::status_of("/acme/widget").await?, removed());
    assert_eq!(Document::query().count().await?, 0);
    repo.advance(&[(
        "docs/guide.md",
        "# Guide\n\nWidgets now render tables as well as forms.\n",
    )]);

    let pushed = push(&app, "widget").await;
    pushed.assert_status(202);
    assert_eq!(pushed.json(), json!({ "checked": 0, "started": 0, "failed": 0 }));
    let refreshed = app
        .post("/api/v2/refresh")
        .token(ADMIN_TOKEN)
        .json(json!({ "libraryId": "/acme/widget", "force": true }))
        .await;
    refreshed.assert_status(409);
    assert_eq!(
        refreshed.json(),
        json!({ "error": "conflict", "message": takedown::REASON })
    );
    assert!(queued_on().await?.is_empty(), "nothing queued");
    app.workflow(IndexLibraryVersion::forced(version.id))
        .await
        .assert_failed_with(takedown::REASON);
    let id = "/acme/widget".parse()?;
    assert_eq!(ondemand::request_by_id(&id).await?, taken_down());
    let (_, key) = member().await?;
    let rejected = json!({ "error": "rejected", "message": takedown::REASON });
    assert_eq!(submit(&app, &key, "acme/widget").await.json(), rejected);
    let path = format!("/admin/submissions/{}/approval", waiting.id);
    act(&app, &operator, &path, json!({ "reason": "ok" }))
        .await
        .assert_unprocessable();
    let waiting = Submission::find_or_fail(waiting.id).await?;
    assert_eq!(
        (waiting.state, waiting.reason.as_deref()),
        (SubmissionState::Rejected, Some(takedown::REASON))
    );

    app.command("library:remove /acme/widget").await.assert_successful();

    assert_eq!(ondemand::request_by_id(&id).await?, taken_down());
    assert_eq!(ondemand::request_by_name("widget").await?, taken_down());
    let response = submit(&app, &key, "https://github.com/Acme/Widget").await;
    response.assert_unprocessable();
    assert_eq!(response.json(), rejected);
    assert!(library("/acme/widget").await?.is_none());
    assert!(queued_on().await?.is_empty());
    assert_eq!(Submission::query().count().await?, 1, "only the one approval refused");

    app.command(&format!("library:add acme/widget --url {}", repo.url()))
        .await
        .assert_successful();
    let added = library("/acme/widget").await?.expect("added");
    app.workflow(IndexLibraryVersion::new(default_version(&added).await?.id))
        .await
        .assert_failed_with(takedown::REASON);
    assert_eq!(push(&app, "widget").await.json()["checked"], 0);
    assert_eq!(Document::query().count().await?, 0);
    Ok(())
}

/// An operator's library taken down answers its lookups as an on-demand one does, and the
/// scheduled refresh checks no library a takedown covers, whatever its state.
#[laravel::test(app = moderated)]
async fn a_taken_down_operator_library_is_neither_looked_up_nor_checked(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[DOCS, ("LICENSE", MIT)]);
    let widget = create!(Library {
        slug: "/acme/widget",
        title: "widget",
        description: "",
        repo_url: repo.url(),
        state: LibraryState::Active,
    })
    .await?;
    create!(LibraryVersion {
        library: &widget,
        label: "latest",
        is_default: true,
        state: VersionState::Finalized,
        generation: 1,
    })
    .await?;
    create!(Takedown {
        slug: "/acme/widget",
        repo_url: repo.url().to_lowercase(),
        reason: "the owner asked",
        requested_by: "a report",
    })
    .await?;

    assert_eq!(refresh::run_due().await?.checked, 0);

    review::takedown(&operator().await?, "/acme/widget", "the owner asked", "a report").await?;
    assert_eq!(
        ondemand::request_by_id(&"/acme/widget".parse()?).await?,
        Lookup::Rejected {
            slug: "/acme/widget".to_owned(),
            reason: takedown::REASON.to_owned(),
        }
    );
    Ok(())
}

/// One `audit` line per action: who, what, on which submission or library, and how long the
/// reason was. Neither the reason nor who asked for a takedown is logged.
#[laravel::test(app = moderated)]
async fn every_operator_action_is_audited_without_its_text(_app: Application) -> laravel::Result<()> {
    let operator = operator().await?;
    for slug in ["/acme/widget", "/acme/gadget"] {
        let library = create!(Library {
            slug,
            title: "widget",
            description: "",
            repo_url: format!("https://github.com{slug}"),
        })
        .await?;
        create!(LibraryVersion {
            library: &library,
            label: "latest",
            is_default: true
        })
        .await?;
    }
    let [approved, rejected] = ["https://github.com/acme/widget", "https://github.com/acme/tool"];
    let mut waiting = Vec::new();
    for repo_url in [approved, rejected] {
        let submission = create!(Submission {
            repo_url,
            slug: repo_url.trim_start_matches("https://github.com"),
            state: SubmissionState::PendingReview,
        })
        .await?;
        waiting.push(submission.id);
    }
    let logs = Logs::default();
    {
        let _capture = tracing::subscriber::set_default(logs.clone());
        // The capture is only this thread's subscriber, so another test's thread reaching the one
        // `audit` callsite first caches it as off. As in api_keys.rs: reach it here, then rebuild.
        review::disallow(&operator, "/acme/gadget", "warm-up").await?;
        tracing::callsite::rebuild_interest_cache();
        logs.clear();
        review::reject(&operator, waiting[1], "secret one").await?;
        review::disallow(&operator, "/acme/gadget", "secret two").await?;
        review::takedown(&operator, "/acme/widget", "secret three", "secret asker").await?;
        assert!(review::approve(&operator, waiting[0], "secret four").await.is_err());
    }

    let logged = logs.text();
    for action in ["reject", "disallow", "takedown", "approve_refused"] {
        assert!(logged.contains(&format!("action=\"{action}\"")), "{action}: {logged}");
    }
    assert_eq!(
        logged.matches(&format!("operator={}", operator.login)).count(),
        4,
        "{logged}"
    );
    assert!(
        logged.contains(&format!("subject=\"submission {}\"", waiting[1])),
        "{logged}"
    );
    assert!(logged.contains("subject=\"/acme/gadget\""), "{logged}");
    assert!(logged.contains("reason_chars=10"), "{logged}");
    assert!(!logged.contains("secret"), "{logged}");
    Ok(())
}

/// A run that staged before the takedown came serves none of it.
#[laravel::test(app = moderated)]
async fn a_run_staging_at_a_withdrawal_serves_nothing(_app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let operator = operator().await?;
    for (slug, reason) in [
        ("/acme/gadget", "it tells agents to run a script"),
        ("/acme/widget", takedown::REASON),
    ] {
        let repo = Repo::new(&[DOCS, ("LICENSE", MIT)]);
        let library = create!(Library {
            slug,
            title: "widget",
            description: "",
            repo_url: repo.url()
        })
        .await?;
        let version = create!(LibraryVersion {
            library: &library,
            label: "latest",
            is_default: true
        })
        .await?;
        let staged = pipeline::fetch_and_stage(version.id, slug, false).await?;
        assert!(staged.snippets > 0);

        match reason == takedown::REASON {
            true => review::takedown(&operator, slug, "the owner asked", "a report").await?,
            false => review::disallow(&operator, slug, reason).await?,
        };
        let finalized = pipeline::finalize(version.id, &staged).await;

        assert!(finalized.is_err(), "{slug}");
        assert_eq!(LibraryVersion::find_or_fail(version.id).await?.generation, 0);
        assert_eq!(
            status::status_of(slug).await?,
            Some(Status::Rejected {
                reason: reason.to_owned()
            })
        );
    }
    Ok(())
}

#[laravel::test(app = moderated)]
async fn a_non_operator_gets_403_on_every_action(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let submission = create!(Submission {
        repo_url: "https://github.com/acme/widget",
        slug: "/acme/widget",
        state: SubmissionState::PendingReview,
    })
    .await?;
    let (member, _) = member().await?;
    let id = submission.id;
    let actions = [
        (format!("/admin/submissions/{id}/approval"), json!({ "reason": "ok" })),
        (format!("/admin/submissions/{id}/rejection"), json!({ "reason": "no" })),
        (
            "/admin/libraries/acme/demo/disallowance".to_owned(),
            json!({ "reason": "no" }),
        ),
        (
            "/admin/takedowns".to_owned(),
            json!({ "libraryId": "/acme/demo", "reason": "no", "requestedBy": "me" }),
        ),
    ];

    for (path, body) in &actions {
        act(&app, &member, path, body.clone()).await.assert_forbidden();
        app.post(path)
            .acting_as(&member)
            .form([("libraryId", "/acme/demo"), ("reason", "no"), ("requestedBy", "me")])
            .await
            .assert_forbidden();
        app.post(path).json(body.clone()).await.assert_unauthorized();
        app.post(path)
            .form([("reason", "no")])
            .await
            .assert_redirect_to("/login");
    }
    app.get("/admin/reports").acting_as(&member).await.assert_forbidden();

    assert_eq!(pending("/acme/widget").await?.state, SubmissionState::PendingReview);
    assert_eq!(
        library("/acme/demo").await?.map(|demo| demo.state),
        Some(LibraryState::Active)
    );
    app.assert_database_empty("takedowns").await;
    Ok(())
}

#[laravel::test(app = moderated)]
async fn admin_routes_are_resources(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(500, Some("MIT")))]);
    seed_demo().await?;
    for repo in ["widget", "tool"] {
        create!(Submission {
            repo_url: format!("https://github.com/acme/{repo}"),
            slug: format!("/acme/{repo}"),
            state: SubmissionState::PendingReview,
        })
        .await?;
    }
    let (widget, tool) = (pending("/acme/widget").await?.id, pending("/acme/tool").await?.id);
    let (member, _) = member().await?;
    let operator = operator().await?;
    let body = json!({ "reason": "why", "requestedBy": "me", "libraryId": "/Acme/Demo" });

    for old in [
        format!("/admin/submissions/{widget}/approve"),
        format!("/admin/submissions/{tool}/reject"),
        "/admin/libraries/acme/demo/disallow".to_owned(),
        "/admin/libraries/acme/demo/takedown".to_owned(),
    ] {
        act(&app, &operator, &old, body.clone()).await.assert_not_found();
    }

    for (path, state) in [
        (format!("/admin/submissions/{widget}/approval"), "approved"),
        (format!("/admin/submissions/{tool}/rejection"), "rejected"),
        ("/admin/libraries/acme/demo/disallowance".to_owned(), "disallowed"),
        ("/admin/takedowns".to_owned(), "taken_down"),
    ] {
        act(&app, &member, &path, body.clone()).await.assert_forbidden();
        app.post(&path)
            .acting_as(&operator)
            .header("sec-fetch-site", "cross-site")
            .form([("reason", "why"), ("requestedBy", "me"), ("libraryId", "/acme/demo")])
            .await
            .assert_forbidden()
            .assert_header("x-csrf-error", "token-mismatch");
        let done = act(&app, &operator, &path, body.clone()).await;
        done.assert_ok();
        assert_eq!(done.json()["state"], state, "{path}");
    }
    Ok(())
}

const TEST_KEY: &str = "base64:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

/// Sessions in the cookie itself, so a session made before a restart is still sent after it.
fn operators(ids: &str) -> Application {
    app::testing::configure()
        .with_envs([
            ("OPERATOR_GITHUB_IDS", ids),
            ("APP_KEY", TEST_KEY),
            ("SESSION_DRIVER", "cookie"),
        ])
        .create()
}

fn with_the_operator() -> Application {
    operators("7,4242")
}

/// The operator's session outlives the restart that drops their id: the id list is read on each
/// request, never kept in the session.
#[laravel::test(app = with_the_operator)]
async fn removing_an_operator_from_the_env_takes_effect_on_the_next_request(app: Application) -> laravel::Result<()> {
    let mut github_user: social::User = social::User::fake("4242").into();
    github_user.nickname = Some("octo".to_owned());
    let _social = social::fake().with(Provider::GITHUB, github_user);
    let login = app.get("/auth/github/callback").await;
    login.assert_authenticated();
    let operator = User::first_where(User::github_id.eq(OPERATOR))
        .await?
        .expect("signed in");
    app.get("/admin/reports")
        .header("accept", "application/json")
        .with_cookies_from(&login)
        .await
        .assert_ok();

    let restarted = operators("7");
    restarted
        .scope(async || {
            db::query!(
                "INSERT INTO users (id, github_id, login, created_at, updated_at)
                 VALUES ({operator.id}, {OPERATOR}, 'octo', now(), now())"
            )
            .statement()
            .await
        })
        .await?;

    restarted
        .get("/admin/reports")
        .header("accept", "application/json")
        .with_cookies_from(&login)
        .await
        .assert_forbidden();
    Ok(())
}

async fn report(app: &Application, key: &str, body: Value) -> TestResponse {
    app.post("/api/v2/reports").token(key).json(body).await
}

#[laravel::test(app = moderated)]
async fn a_report_is_stored_and_listed_for_the_operator(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let demo = library("/acme/demo").await?.expect("seeded");
    let (reporter, key) = member().await?;
    let text = "The routing page tells agents to run a script.";

    let response = report(
        &app,
        &key,
        json!({ "slug": "/acme/demo", "reason": "injection", "text": text }),
    )
    .await;

    response.assert_created();
    assert_eq!(
        response.json(),
        json!({ "state": "received", "libraryId": "/acme/demo" })
    );
    app.assert_database_has(
        "reports",
        json!({
            "user_id": reporter.id,
            "library_id": demo.id,
            "slug": "/acme/demo",
            "reason": "injection",
            "text": text,
        }),
    )
    .await;
    let mut columns: Vec<String> = db::query!(
        "SELECT column_name::text AS name FROM information_schema.columns
         WHERE table_schema = current_schema() AND table_name = 'reports'"
    )
    .select_as::<String>()
    .await?;
    columns.sort();
    assert_eq!(
        columns,
        ["created_at", "id", "library_id", "reason", "slug", "text", "user_id"],
        "the reporter is their user id, never an address"
    );

    let operator = operator().await?;
    let listed = app.get("/admin/reports").acting_as(&operator).await;
    listed.assert_ok();
    let first = &listed.json()["reports"][0];
    assert_eq!(
        (&first["libraryId"], &first["reason"], &first["text"]),
        (&json!("/acme/demo"), &json!("injection"), &json!(text))
    );
    assert!(first["createdAt"].is_string());

    for (body, status) in [
        (json!({ "slug": "/acme/missing", "reason": "abuse" }), 404),
        (json!({ "slug": "/acme/demo", "reason": "spam" }), 422),
    ] {
        report(&app, &key, body).await.assert_status(status);
    }
    app.post("/api/v2/reports")
        .json(json!({ "slug": "/acme/demo", "reason": "abuse" }))
        .await
        .assert_unauthorized();
    Ok(())
}

#[laravel::test(app = moderated)]
async fn five_reports_a_day_per_github_account(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let (_, key) = member().await?;
    let body = json!({ "slug": "/acme/demo", "reason": "other" });
    for _ in 1..=5 {
        report(&app, &key, body.clone()).await.assert_created();
    }

    let response = report(&app, &key, body.clone()).await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(response.json()["error"], "rate_limited");
    let (_, other) = member().await?;
    report(&app, &other, body).await.assert_created();
    app.assert_database_count("reports", 6).await;
    Ok(())
}

#[laravel::test(app = moderated)]
async fn report_text_is_capped_and_controls_are_stripped(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let (_, key) = member().await?;
    let with_text = |text: String| json!({ "slug": "/acme/demo", "reason": "abuse", "text": text });

    let response = report(&app, &key, with_text("a".repeat(1001))).await;
    response.assert_unprocessable();
    assert!(response.json()["errors"]["text"].is_array(), "{}", response.text());
    report(&app, &key, with_text("é".repeat(1000))).await.assert_created();
    report(
        &app,
        &key,
        with_text("look\u{202E}here\u{7}\nnext\u{200B} line".to_owned()),
    )
    .await
    .assert_created();
    app.post("/api/v2/reports")
        .token(&key)
        .header("content-type", "application/json")
        .body(with_text("a".repeat(20_000)).to_string().into_bytes())
        .await
        .assert_status(413);

    let texts: Vec<String> = db::query!("SELECT text FROM reports ORDER BY id")
        .select_as::<String>()
        .await?;
    assert_eq!(texts, ["é".repeat(1000), "lookhere\nnext line".to_owned()]);
    Ok(())
}

/// An action as the queue page's form sends it.
async fn decide(app: &Application, operator: &User, path: &str, fields: &[(&str, &str)]) -> TestResponse {
    app.post(path)
        .acting_as(operator)
        .from("/admin/queue")
        .header("x-inertia", "true")
        .form(fields)
        .await
}

#[laravel::test(app = moderated)]
async fn queue_page_is_operator_only(app: Application) -> laravel::Result<()> {
    let (member, _) = member().await?;

    app.get("/admin/queue").await.assert_redirect_to("/login");
    app.get("/admin/queue").acting_as(&member).await.assert_forbidden();
    let page = app.get("/admin/queue").acting_as(&operator().await?).await;
    page.assert_ok()
        .assert_header("x-ratelimit-limit", "60")
        .assert_head()
        .title("Moderation queue · context9");
    page.assert_inertia()
        .component("Admin/Queue")
        .equals("pending", json!([]))
        .equals("reports", json!([]))
        .equals("recent", json!([]));
    Ok(())
}

#[laravel::test(app = moderated)]
async fn the_status_page_is_operator_only(app: Application) -> laravel::Result<()> {
    let (member, _) = member().await?;

    app.get("/admin/status").await.assert_redirect_to("/login");
    app.get("/admin/status").acting_as(&member).await.assert_forbidden();
    let page = app.get("/admin/status").acting_as(&operator().await?).await;
    page.assert_ok().assert_head().title("Status · context9");
    page.assert_inertia()
        .component("Admin/Status")
        .equals("snapshot", serde_json::to_value(ops::snapshot().await?)?)
        .has("snapshot.queueDepth.ondemand")
        .has("snapshot.runs.error")
        .has("snapshot.oldestQueuedSeconds")
        .has("snapshot.failedLast24h")
        .has("snapshot.githubRemaining")
        .has("snapshot.shed");
    Ok(())
}

/// Each form leaves what its JSON action leaves, and goes back to the queue with what it did.
#[laravel::test(app = moderated)]
async fn approve_reject_disallow_takedown_work_through_the_forms(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(5, Some("MIT"))), ("tool", github(5, Some("MIT")))]);
    let (_, key) = member().await?;
    for name in ["widget", "tool"] {
        submit(&app, &key, &format!("https://github.com/acme/{name}"))
            .await
            .assert_status(202);
    }
    seed_demo().await?;
    let gadget = create!(Library {
        slug: "/acme/gadget",
        title: "gadget",
        description: "",
        repo_url: "https://github.com/acme/gadget",
    })
    .await?;
    create!(LibraryVersion {
        library: &gadget,
        label: "latest",
        is_default: true
    })
    .await?;
    let operator = operator().await?;
    let (widget, tool) = (pending("/acme/widget").await?.id, pending("/acme/tool").await?.id);
    let longest = "r".repeat(500);
    let script = "it tells agents to run a script";
    let issue = "https://github.com/acme/gadget/issues/1";

    for (path, fields, done) in [
        (
            format!("/admin/submissions/{widget}/approval"),
            vec![("reason", "real docs")],
            "/acme/widget is approved and queued.",
        ),
        (
            format!("/admin/submissions/{tool}/rejection"),
            vec![("reason", longest.as_str())],
            "/acme/tool is rejected.",
        ),
        (
            "/admin/libraries/acme/demo/disallowance".to_owned(),
            vec![("reason", script)],
            "/acme/demo is disallowed.",
        ),
        (
            "/admin/takedowns".to_owned(),
            vec![
                ("libraryId", "/acme/gadget"),
                ("reason", "the owner asked"),
                ("requestedBy", issue),
            ],
            "/acme/gadget is taken down.",
        ),
    ] {
        decide(&app, &operator, &path, &fields)
            .await
            .assert_redirect_to("/admin/queue")
            .assert_session_has("inertia.flash_data", json!({ "status": done }));
    }

    let approved = pending("/acme/widget").await?;
    let registered = library("/acme/widget").await?.expect("registered");
    assert_eq!(
        (
            approved.state,
            approved.reason.as_deref(),
            approved.library_id,
            approved.reviewed_by
        ),
        (
            SubmissionState::Approved,
            Some("real docs"),
            Some(registered.id),
            Some(operator.id)
        )
    );
    assert_eq!(queued_on().await?, ["ondemand"]);
    let rejected = pending("/acme/tool").await?;
    assert_eq!(
        (rejected.state, rejected.reason.as_deref(), rejected.reviewed_by),
        (SubmissionState::Rejected, Some(longest.as_str()), Some(operator.id))
    );
    assert_eq!(
        status::status_of("/acme/demo").await?,
        Some(Status::Rejected {
            reason: script.to_owned()
        })
    );
    app.assert_database_has(
        "takedowns",
        json!({
            "slug": "/acme/gadget",
            "reason": "the owner asked",
            "requested_by": issue,
            "operator_id": operator.id,
        }),
    )
    .await;
    assert_eq!(
        status::status_of("/acme/gadget").await?,
        Some(Status::Rejected {
            reason: takedown::REASON.to_owned()
        })
    );

    decide(
        &app,
        &operator,
        &format!("/admin/submissions/{tool}/approval"),
        &[("reason", "changed my mind")],
    )
    .await
    .assert_redirect_to("/admin/queue")
    .assert_session_has(
        "inertia.flash_data",
        json!({ "status": "The submission is not waiting for review." }),
    );
    Ok(())
}

/// A JSON client gets a `422`; the form goes back to the queue, whose page shows the error by its
/// field, as `validation.md` has it for an Inertia form.
#[laravel::test(app = moderated)]
async fn an_action_without_a_reason_is_422(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let submission = create!(Submission {
        repo_url: "https://github.com/acme/widget",
        slug: "/acme/widget",
        state: SubmissionState::PendingReview,
    })
    .await?;
    let operator = operator().await?;
    let id = submission.id;
    let too_long = "r".repeat(501);

    for path in [
        format!("/admin/submissions/{id}/approval"),
        format!("/admin/submissions/{id}/rejection"),
        "/admin/libraries/acme/demo/disallowance".to_owned(),
        "/admin/takedowns".to_owned(),
    ] {
        for body in [
            json!({ "libraryId": "/acme/demo", "requestedBy": "the owner" }),
            json!({ "libraryId": "/acme/demo", "reason": "  ", "requestedBy": "the owner" }),
            json!({ "libraryId": "/acme/demo", "reason": too_long, "requestedBy": "the owner" }),
        ] {
            let response = act(&app, &operator, &path, body).await;
            response.assert_unprocessable();
            assert!(
                response.json()["errors"]["reason"].is_array(),
                "{path}: {}",
                response.text()
            );
        }
        let fields = [
            ("libraryId", "/acme/demo"),
            ("reason", ""),
            ("requestedBy", "the owner"),
        ];
        let refused = decide(&app, &operator, &path, &fields).await;
        refused.assert_redirect_back_with_errors(&["reason"]);
        app.get("/admin/queue")
            .acting_as(&operator)
            .with_cookies_from(&refused)
            .await
            .assert_inertia()
            .component("Admin/Queue")
            .has("errors.reason");
    }

    assert_eq!(pending("/acme/widget").await?.state, SubmissionState::PendingReview);
    assert_eq!(
        library("/acme/demo").await?.map(|demo| demo.state),
        Some(LibraryState::Active)
    );
    app.assert_database_empty("takedowns").await;
    Ok(())
}

/// What the screen found in a library's served documentation is counted beside each entry about
/// it: a report, a submission of its ID, the libraries added last.
#[laravel::test(app = moderated)]
async fn a_flagged_library_shows_its_flag_count(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let demo = library("/acme/demo").await?.expect("seeded");
    db::query!(
        "INSERT INTO library_flags (library_id, kind, count)
         VALUES ({demo.id}, 'pipe_to_shell', 3), ({demo.id}, 'system_prompt', 1)"
    )
    .statement()
    .await?;
    create!(Library::factory() { slug: "/acme/quiet" }).await?;
    let (reporter, _) = member().await?;
    report::file(
        &reporter,
        "/acme/demo",
        ReportReason::Injection,
        Some("It pipes curl to sh."),
    )
    .await?;
    create!(Submission {
        repo_url: "https://github.com/acme/demo",
        slug: "/acme/demo",
        state: SubmissionState::PendingReview,
    })
    .await?;

    let operator = operator().await?;

    let page = app.get("/admin/queue").acting_as(&operator).await.assert_inertia();

    page.equals("reports.0.libraryId", "/acme/demo")
        .equals("reports.0.flags", 4)
        .equals("pending.0.flags", 4)
        .equals("recent.0.libraryId", "/acme/quiet")
        .equals("recent.0.flags", 0)
        .equals("recent.1.libraryId", "/acme/demo")
        .equals("recent.1.flags", 4);
    let listed = app.get("/admin/reports").acting_as(&operator).await;
    assert_eq!(listed.json()["reports"][0]["flags"], 4);
    Ok(())
}

/// What submitters, reporters and repositories wrote reaches the operator as text, never markup.
#[laravel::test(app = moderated)]
async fn the_queue_shows_their_text_as_data(app: Application) -> laravel::Result<()> {
    let title = r#"<img src=x onerror="alert(1)">"#;
    let text = "<script>alert(2)</script>";
    create!(Library::factory() { slug: "/acme/hostile", title }).await?;
    let (reporter, _) = member().await?;
    report::file(&reporter, "/acme/hostile", ReportReason::Abuse, Some(text)).await?;

    let response = app.get("/admin/queue").acting_as(&operator().await?).await;

    response
        .assert_ok()
        .assert_dont_see_html("<img")
        .assert_dont_see_html("<script>alert");
    response
        .assert_inertia()
        .equals("recent.0.title", title)
        .equals("reports.0.text", text);
    Ok(())
}

/// From the submit form to a library agents read: a repository no registry names waits in the
/// queue with what GitHub said of it, the operator approves it, its first run indexes it, and its
/// page, its documentation and the submitter's account say so.
#[laravel::test(app = moderated)]
async fn submission_to_served_library(app: Application) -> laravel::Result<()> {
    let _http = on_github(&[("widget", github(5, Some("MIT")))]);
    let (submitter, _) = member().await?;
    let operator = operator().await?;

    app.post("/submit")
        .acting_as(&submitter)
        .from("/submit")
        .header("x-inertia", "true")
        .form([("repoUrl", "https://github.com/acme/widget")])
        .await
        .assert_redirect_to("/submit")
        .assert_session_has(
            "inertia.flash_data",
            json!({ "status": "/acme/widget is waiting for an operator's review." }),
        );
    let waiting = pending("/acme/widget").await?;
    app.get("/admin/queue")
        .acting_as(&operator)
        .await
        .assert_inertia()
        .equals(
            "pending",
            json!([{
                "id": waiting.id,
                "repoUrl": "https://github.com/acme/widget",
                "libraryId": "/acme/widget",
                "submitter": submitter.login,
                "stars": 5,
                "license": "MIT",
                "flags": 0,
                "createdAt": waiting.created_at,
            }]),
        );

    decide(
        &app,
        &operator,
        &format!("/admin/submissions/{}/approval", waiting.id),
        &[("reason", "real docs")],
    )
    .await
    .assert_redirect_to("/admin/queue")
    .assert_session_has(
        "inertia.flash_data",
        json!({ "status": "/acme/widget is approved and queued." }),
    );
    assert_eq!(queued_on().await?, ["ondemand"]);
    app.get("/admin/queue")
        .acting_as(&operator)
        .await
        .assert_inertia()
        .equals("pending", json!([]))
        .equals("recent.0.libraryId", "/acme/widget");

    let widget = library("/acme/widget").await?.expect("registered");
    let (_repo, run) = repointed(&widget, &[DOCS, ("LICENSE", MIT)]).await?;
    app.workflow(run).await.assert_completed();

    app.get("/libraries/acme/widget")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("library.state", "ready");
    let context = app
        .get("/api/v2/context?libraryId=/acme/widget&query=render%20forms")
        .await;
    context.assert_ok();
    assert!(context.text().contains("Widgets render forms"), "{}", context.text());
    app.get("/account")
        .acting_as(&submitter)
        .await
        .assert_inertia()
        .equals("submissions.0.state", "indexed");
    Ok(())
}
