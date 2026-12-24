use std::time::{Duration, Instant};

use app::models::{
    FoundVia, Library, LibraryOrigin, LibraryState, LibraryVersion, Submission, SubmissionState, User, VersionState,
    api_key,
};
use app::ondemand::{self, Lookup};
use app::submissions::{self, Submitted};
use laravel::http::client::{self, HttpFake};
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::{Dates, ToSpan};
use laravel::{db, process};
use serde_json::{Value, json};

/// On-demand on and runs queued on the database, as in production, so nothing a submission starts
/// runs inside the request.
fn hosted() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

fn github(stars: i64, license: &str) -> Value {
    json!({ "stargazers_count": stars, "archived": false, "size": 2_000, "license": { "spdx_id": license } })
}

/// npm names github.com/acme/widget as `widget`'s repository, and GitHub says `repo` of it.
fn named(repo: Value) -> HttpFake {
    client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", repo)
        .with("*", 404)
}

/// No registry knows acme/widget, and GitHub says `repo` of it.
fn unnamed(repo: Value) -> HttpFake {
    client::fake()
        .with("api.github.com/repos/acme/widget", repo)
        .with("*", 404)
}

/// A user and their key.
async fn member() -> laravel::Result<(User, String)> {
    let user = User::factory().create().await?;
    let (key, _) = api_key::issue(&user, None).await?;
    Ok((user, key))
}

async fn submit(app: &Application, key: &str, repo_url: &str) -> TestResponse {
    app.post("/api/v2/submissions")
        .token(key)
        .json(json!({ "repoUrl": repo_url }))
        .await
}

fn rejected(reason: &str) -> Value {
    json!({ "error": "rejected", "message": reason })
}

async fn queued_on() -> laravel::Result<Vec<String>> {
    db::query!("SELECT queue FROM jobs ORDER BY id")
        .select_as::<String>()
        .await
}

async fn libraries() -> laravel::Result<u64> {
    Library::query().count().await
}

#[laravel::test(app = hosted)]
async fn a_registry_named_repo_is_queued_like_an_on_demand_lookup(app: Application) -> laravel::Result<()> {
    let _http = named(github(500, "MIT"));
    let (user, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(
        response.json(),
        json!({ "state": "queued", "libraryId": "/acme/widget" })
    );
    let library = Library::first_where(Library::slug.eq("/acme/widget"))
        .await?
        .expect("the library");
    assert_eq!(
        (library.origin, library.found_via),
        (LibraryOrigin::OnDemand, FoundVia::Registry)
    );
    assert_eq!(queued_on().await?, ["ondemand"]);
    let submission = Submission::query().first_or_fail().await?;
    assert_eq!(
        (
            submission.user_id,
            submission.state,
            submission.library_id,
            submission.repo_url.as_str()
        ),
        (
            Some(user.id),
            SubmissionState::Queued,
            Some(library.id),
            "https://github.com/acme/widget"
        )
    );
    Ok(())
}

/// Three stars: the floor a registry's pick needs is waived, as the operator decides.
#[laravel::test(app = hosted)]
async fn an_unnamed_repo_waits_for_the_operator(app: Application) -> laravel::Result<()> {
    let _http = unnamed(github(3, "MIT"));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(
        response.json(),
        json!({ "state": "pending_review", "libraryId": "/acme/widget" })
    );
    assert_eq!(libraries().await?, 0);
    assert!(queued_on().await?.is_empty());
    let submission = Submission::query().first_or_fail().await?;
    assert_eq!(
        (submission.state, submission.library_id, submission.slug.as_str()),
        (SubmissionState::PendingReview, None, "/acme/widget")
    );
    Ok(())
}

/// The star floor is read from GitHub's API, so a repository elsewhere is not queued unreviewed.
#[laravel::test(app = hosted)]
async fn a_named_repo_off_github_waits_for_the_operator(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "https://gitlab.com/acme/widget" }),
        )
        .with("*", 404);
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://gitlab.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(response.json()["state"], "pending_review");
    assert_eq!(libraries().await?, 0);
    Ok(())
}

fn on_demand_off() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "false")
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

#[laravel::test(app = on_demand_off)]
async fn with_on_demand_off_a_named_repo_waits_for_the_operator(app: Application) -> laravel::Result<()> {
    let _http = named(github(500, "MIT"));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(response.json()["state"], "pending_review");
    assert_eq!(libraries().await?, 0);
    assert!(queued_on().await?.is_empty());
    Ok(())
}

/// A token with scopes shows GitHub's private repositories; one without answers 404 for them.
#[laravel::test(app = hosted)]
async fn a_private_repo_is_rejected_with_the_same_text_as_on_demand(app: Application) -> laravel::Result<()> {
    let _http = unnamed(json!({ "stargazers_count": 500, "private": true, "license": { "spdx_id": "MIT" } }));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    let Lookup::Rejected { reason, .. } = ondemand::request_by_id(&"/acme/widget".parse()?).await? else {
        panic!("on demand rejects it too");
    };
    assert_eq!(reason, "the repository is not public");
    response.assert_unprocessable();
    assert_eq!(response.json(), rejected(&reason));

    let _http = client::fake().with("*", 404);
    let response = submit(&app, &key, "https://github.com/acme/hidden").await;
    response.assert_unprocessable();
    assert_eq!(
        response.json(),
        rejected("the repository does not exist or is not public")
    );
    assert_eq!(libraries().await?, 0);
    let kept: Vec<String> = Submission::all().await?.into_iter().map(|row| row.slug).collect();
    assert_eq!(
        kept,
        ["/acme/widget"],
        "a 404 may change, so it is not kept for 30 days"
    );
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_non_osi_licence_is_rejected(app: Application) -> laravel::Result<()> {
    let _http = unnamed(github(3, "BUSL-1.1"));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_unprocessable();
    assert_eq!(
        response.json(),
        rejected("licence BUSL-1.1 is not an OSI-approved licence we index")
    );
    let submission = Submission::query().first_or_fail().await?;
    assert_eq!(
        (submission.state, submission.reason.as_deref()),
        (
            SubmissionState::Rejected,
            Some("licence BUSL-1.1 is not an OSI-approved licence we index")
        )
    );
    Ok(())
}

#[laravel::test(app = hosted)]
async fn an_unallowed_host_is_rejected(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://git.example.com/acme/widget").await;

    response.assert_unprocessable();
    assert_eq!(response.json(), rejected("it is not allowed on this server"));
    http.assert_nothing_sent();
    app.assert_database_empty("submissions").await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_5gb_repo_is_rejected_before_any_clone(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let _http = named(json!({
        "stargazers_count": 500,
        "size": 5 * 1024 * 1024,
        "license": { "spdx_id": "MIT" }
    }));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_unprocessable();
    assert_eq!(response.json(), rejected("the repository is 5 GB or more"));
    assert_eq!(libraries().await?, 0);
    assert!(queued_on().await?.is_empty());
    processes.assert_nothing_ran();
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_duplicate_of_an_existing_library_answers_existing(app: Application) -> laravel::Result<()> {
    create!(Library::factory() { slug: "/acme/widget", repo_url: "https://github.com/acme/widget" }).await?;
    let http = client::fake();
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/Acme/Widget/tree/main").await;

    response.assert_ok();
    assert_eq!(
        response.json(),
        json!({ "state": "existing", "libraryId": "/acme/widget" })
    );
    http.assert_nothing_sent();
    app.assert_database_empty("submissions").await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_duplicate_open_submission_answers_the_same_row(app: Application) -> laravel::Result<()> {
    let http = unnamed(github(3, "MIT"));
    let (_, first) = member().await?;
    let (_, second) = member().await?;
    submit(&app, &first, "https://github.com/acme/widget")
        .await
        .assert_status(202);
    let sent = http.sent().len();

    let response = submit(&app, &second, "acme/widget").await;

    response.assert_status(202);
    assert_eq!(
        response.json(),
        json!({ "state": "pending_review", "libraryId": "/acme/widget" })
    );
    assert_eq!(http.sent().len(), sent, "nobody asked again");
    app.assert_database_count("submissions", 1).await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_rejected_repo_is_not_retried_for_30_days(app: Application) -> laravel::Result<()> {
    let http = unnamed(github(500, "BUSL-1.1"));
    let (_, key) = member().await?;
    let busl = rejected("licence BUSL-1.1 is not an OSI-approved licence we index");
    let response = submit(&app, &key, "https://github.com/acme/widget").await;
    assert_eq!(response.json(), busl);
    let sent = http.sent().len();

    app.travel(29.days());
    let response = submit(&app, &key, "https://github.com/acme/widget").await;
    response.assert_unprocessable();
    assert_eq!(response.json(), busl);
    assert_eq!(http.sent().len(), sent, "the stored reason, without asking again");

    app.travel(2.days());
    submit(&app, &key, "https://github.com/acme/widget")
        .await
        .assert_unprocessable();
    assert!(http.sent().len() > sent, "checked again after 30 days");
    Ok(())
}

#[laravel::test(app = hosted)]
async fn five_a_day_per_user(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("api.github.com/repos/*", github(3, "MIT"))
        .with("*", 404);
    let (_, key) = member().await?;
    for n in 1..=5 {
        submit(&app, &key, &format!("https://github.com/acme/widget-{n}"))
            .await
            .assert_status(202);
    }

    let response = submit(&app, &key, "https://github.com/acme/widget-6").await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(response.json()["error"], "rate_limited");
    let (_, other) = member().await?;
    submit(&app, &other, "https://github.com/acme/widget-6")
        .await
        .assert_status(202);
    Ok(())
}

#[laravel::test(app = hosted)]
async fn an_anonymous_submit_is_401(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let key_required = json!({
        "error": "unauthorized",
        "message": "This route needs an API key: make one on your account page and send it as Authorization: Bearer ctx9sk-…."
    });

    for response in [
        app.post("/api/v2/submissions")
            .json(json!({ "repoUrl": "https://github.com/acme/widget" }))
            .await,
        submit(&app, "an-upstream-key", "https://github.com/acme/widget").await,
        app.get("/api/v2/submissions").await,
    ] {
        response
            .assert_unauthorized()
            .assert_header("www-authenticate", "Bearer");
        assert_eq!(response.json(), key_required);
    }

    http.assert_nothing_sent();
    app.assert_database_empty("submissions").await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn the_global_pending_review_queue_is_capped_at_200(app: Application) -> laravel::Result<()> {
    db::query!(
        "INSERT INTO submissions (repo_url, slug, state)
         SELECT 'https://github.com/acme/r' || n, '/acme/r' || n, 'pending_review' FROM generate_series(1, 200) n"
    )
    .statement()
    .await?;
    let http = client::fake();
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(503).assert_header_present("retry-after");
    assert_eq!(response.json()["error"], "busy");
    http.assert_nothing_sent();
    app.assert_database_count("submissions", 200).await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn the_submit_never_runs_a_clone_inline(app: Application) -> laravel::Result<()> {
    let processes = process::fake().prevent_stray_processes();
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/*", github(500, "MIT"))
        .with("*", 404);
    let (_, key) = member().await?;
    let resolve_timeout = Duration::from_secs(6);

    for (repo_url, state) in [
        ("https://github.com/acme/widget", "queued"),
        ("https://github.com/acme/gadget", "pending_review"),
    ] {
        let started = Instant::now();
        let response = submit(&app, &key, repo_url).await;
        assert!(
            started.elapsed() < resolve_timeout,
            "{repo_url}: {:?}",
            started.elapsed()
        );
        response.assert_status(202);
        assert_eq!(response.json()["state"], state);
    }
    processes.assert_nothing_ran();
    Ok(())
}

#[laravel::test(app = hosted)]
async fn an_unreadable_or_overlong_url_is_refused(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let (_, key) = member().await?;

    let response = submit(&app, &key, &format!("https://github.com/acme/{}", "a".repeat(300))).await;
    response.assert_unprocessable();
    assert!(response.json()["errors"]["repoUrl"].is_array(), "{}", response.text());

    let response = submit(&app, &key, "not a repository").await;
    response.assert_unprocessable();
    assert_eq!(
        response.json(),
        rejected("it is not a repository URL, such as https://github.com/owner/name")
    );
    http.assert_nothing_sent();
    app.assert_database_empty("submissions").await;
    Ok(())
}

#[laravel::test(app = hosted)]
async fn the_list_is_the_callers_own_newest_first(app: Application) -> laravel::Result<()> {
    let (user, key) = member().await?;
    let (other, _) = member().await?;
    db::query!(
        "INSERT INTO submissions (user_id, repo_url, slug, state, reason)
         SELECT {user.id}, 'https://github.com/acme/r' || n, '/acme/r' || n, 'rejected', 'no' FROM generate_series(1, 51) n"
    )
    .statement()
    .await?;
    db::query!(
        "INSERT INTO submissions (user_id, repo_url, slug, state) VALUES ({other.id}, 'https://github.com/x/y', '/x/y', 'pending_review')"
    )
    .statement()
    .await?;

    let response = app.get("/api/v2/submissions").token(&key).await;

    response.assert_ok();
    let listed = response.json()["submissions"].as_array().cloned().unwrap_or_default();
    assert_eq!(listed.len(), 50);
    assert_eq!(
        (
            &listed[0]["libraryId"],
            &listed[0]["repoUrl"],
            &listed[0]["state"],
            &listed[0]["reason"]
        ),
        (
            &json!("/acme/r51"),
            &json!("https://github.com/acme/r51"),
            &json!("rejected"),
            &json!("no")
        )
    );
    assert!(listed[0]["createdAt"].is_string());
    assert!(
        listed.iter().all(|row| row["libraryId"] != "/x/y"),
        "only the caller's own"
    );
    Ok(())
}

fn one_global_lookup_an_hour() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("ONDEMAND_GLOBAL_PER_HOUR", "1")
        .create()
}

/// A named repository starts an on-demand run, so it spends what a lookup spends: no number of
/// accounts lifts the global caps.
#[laravel::test(app = one_global_lookup_an_hour)]
async fn a_named_repo_spends_the_on_demand_quota(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with(
            "registry.npmjs.org/gadget/*",
            json!({ "repository": "github:acme/gadget" }),
        )
        .with("api.github.com/repos/*", github(500, "MIT"))
        .with("*", 404);
    let (_, first) = member().await?;
    let (_, second) = member().await?;
    submit(&app, &first, "https://github.com/acme/widget")
        .await
        .assert_status(202);

    let response = submit(&app, &second, "https://github.com/acme/gadget").await;

    response.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(libraries().await?, 1);
    assert_eq!(queued_on().await?, ["ondemand"]);
    app.assert_database_count("submissions", 1).await;
    Ok(())
}

/// Approval waives the star floor, so a repository that fails only that waits for the operator.
#[laravel::test(app = hosted)]
async fn a_named_repo_below_the_star_floor_waits_for_the_operator(app: Application) -> laravel::Result<()> {
    let _http = named(github(10, "MIT"));
    let (_, key) = member().await?;

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(
        response.json(),
        json!({ "state": "pending_review", "libraryId": "/acme/widget" })
    );
    assert_eq!(libraries().await?, 0);
    assert!(queued_on().await?.is_empty());
    Ok(())
}

#[laravel::test(app = hosted)]
async fn a_queued_repo_whose_library_was_removed_is_checked_again(app: Application) -> laravel::Result<()> {
    let _http = named(github(500, "MIT"));
    let (_, key) = member().await?;
    submit(&app, &key, "https://github.com/acme/widget")
        .await
        .assert_status(202);
    app.command("library:remove /acme/widget").await.assert_successful();

    let response = submit(&app, &key, "https://github.com/acme/widget").await;

    response.assert_status(202);
    assert_eq!(response.json()["state"], "queued");
    let library = Library::first_where(Library::slug.eq("/acme/widget"))
        .await?
        .expect("registered again");
    let rows: Vec<(SubmissionState, Option<u64>)> = Submission::query()
        .order_by(Submission::id.asc())
        .get()
        .await?
        .into_iter()
        .map(|row| (row.state, row.library_id))
        .collect();
    assert_eq!(
        rows,
        [
            (SubmissionState::Failed, None),
            (SubmissionState::Queued, Some(library.id))
        ]
    );
    Ok(())
}

/// The pipeline never writes to submissions: a queued one reads as its library stands.
#[laravel::test(app = hosted)]
async fn the_list_shows_a_queued_repo_as_its_library_stands(app: Application) -> laravel::Result<()> {
    let (user, key) = member().await?;
    let licence = "licence none is not an OSI-approved licence we index";
    for (name, library_state, state, generation, error) in [
        ("served", LibraryState::Active, VersionState::Finalized, 1, None),
        (
            "broken",
            LibraryState::Queued,
            VersionState::Error,
            0,
            Some("no documentation files found"),
        ),
        (
            "withdrawn",
            LibraryState::Disallowed,
            VersionState::Error,
            0,
            Some(licence),
        ),
        ("waiting", LibraryState::Queued, VersionState::Queued, 0, None),
    ] {
        let slug = format!("/acme/{name}");
        let library =
            create!(Library::factory() { slug: &slug, origin: LibraryOrigin::OnDemand, state: library_state }).await?;
        create!(LibraryVersion::factory() { library: &library, state, generation, error: error.map(str::to_owned) })
            .await?;
        create!(Submission {
            user_id: user.id,
            repo_url: format!("https://github.com/acme/{name}"),
            slug,
            state: SubmissionState::Queued,
            library_id: library.id,
        })
        .await?;
    }
    create!(Submission {
        user_id: user.id,
        repo_url: "https://github.com/acme/gone",
        slug: "/acme/gone",
        state: SubmissionState::Queued,
    })
    .await?;

    let response = app.get("/api/v2/submissions").token(&key).await;

    response.assert_ok();
    let listed: Vec<(Value, Value, Value)> = response.json()["submissions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row["libraryId"].clone(), row["state"].clone(), row["reason"].clone()))
        .collect();
    assert_eq!(
        listed,
        [
            (json!("/acme/gone"), json!("failed"), json!("the library was removed")),
            (json!("/acme/waiting"), json!("queued"), Value::Null),
            (json!("/acme/withdrawn"), json!("rejected"), json!(licence)),
            (
                json!("/acme/broken"),
                json!("failed"),
                json!("no documentation files found")
            ),
            (json!("/acme/served"), json!("indexed"), Value::Null),
        ]
    );
    Ok(())
}

/// The key route already needs such an account; the browser's form will call the same `submit`.
#[laravel::test(app = hosted)]
async fn a_github_account_younger_than_30_days_cannot_submit(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let young = create!(User::factory() { github_created_at: laravel::now().minus(10.days()) }).await?;

    let answer = submissions::submit(&young, "https://github.com/acme/widget").await?;

    assert_eq!(
        answer,
        Submitted::Rejected {
            reason: "the GitHub account is not 30 days old yet".to_owned()
        }
    );
    http.assert_nothing_sent();
    Ok(())
}

fn one_a_day() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("LIMIT_SUBMISSIONS_PER_DAY", "1")
        .create()
}

#[laravel::test(app = one_a_day)]
async fn the_daily_quota_follows_the_github_account(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("api.github.com/repos/*", github(3, "MIT"))
        .with("*", 404);
    let (user, key) = member().await?;
    submit(&app, &key, "https://github.com/acme/one")
        .await
        .assert_status(202);
    db::query!("DELETE FROM users WHERE id = {user.id}").statement().await?;

    let again = create!(User::factory() { github_id: user.github_id }).await?;
    let (key, _) = api_key::issue(&again, None).await?;

    submit(&app, &key, "https://github.com/acme/two")
        .await
        .assert_too_many_requests();
    let row = Submission::query().first_or_fail().await?;
    assert_eq!(row.user_id, None, "a deleted account's submissions keep no user");
    Ok(())
}

#[laravel::test(app = one_a_day)]
async fn the_free_answers_spend_no_quota(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("api.github.com/repos/*", github(3, "MIT"))
        .with("*", 404);
    create!(Library::factory() { slug: "/acme/there", repo_url: "https://github.com/acme/there" }).await?;
    for (name, state, reason) in [
        ("open", SubmissionState::PendingReview, None),
        ("refused", SubmissionState::Rejected, Some("the repository is archived")),
    ] {
        create!(Submission {
            repo_url: format!("https://github.com/acme/{name}"),
            slug: format!("/acme/{name}"),
            state,
            reason: reason.map(str::to_owned),
        })
        .await?;
    }
    let (_, key) = member().await?;

    submit(&app, &key, "acme/there").await.assert_ok();
    submit(&app, &key, "acme/open").await.assert_status(202);
    submit(&app, &key, "acme/refused").await.assert_unprocessable();

    submit(&app, &key, "acme/new").await.assert_status(202);
    submit(&app, &key, "acme/newer").await.assert_too_many_requests();
    Ok(())
}
