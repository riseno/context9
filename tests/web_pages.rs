use app::models::{
    ApiKey, IndexRun, Library, LibraryOrigin, LibraryState, LibraryVersion, Report, ReportReason, Submission,
    SubmissionState, Takedown, User, VersionState, api_key, takedown,
};
use app::retrieval;
use app::submissions::review;
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::http::client;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::{Dates, Timestamp, ToSpan};
use laravel::workflow;
use serde_json::Value;
use sha2::{Digest, Sha256};

const URL: &str = "https://context9.example.com";
const OPERATOR: i64 = 4242;

fn hosted() -> Application {
    app::testing::configure()
        .with_envs([("APP_URL", URL), ("OPERATOR_GITHUB_IDS", "4242")])
        .create()
}

async fn library(state: LibraryState, versions: &[(bool, i32, i64)]) -> laravel::Result<Library> {
    let library = create!(Library::factory() { state }).await?;
    for (index, &(is_default, generation, snippets)) in versions.iter().enumerate() {
        create!(LibraryVersion::factory() {
            library: &library,
            label: format!("v{index}"),
            is_default,
            state: VersionState::Finalized,
            generation,
            total_snippets: snippets,
        })
        .await?;
    }
    Ok(library)
}

#[laravel::test(app = hosted)]
async fn home_has_stats_and_client_snippets(app: Application) -> laravel::Result<()> {
    library(LibraryState::Active, &[(true, 2, 40), (false, 1, 10), (false, 0, 7)]).await?;
    library(LibraryState::Disallowed, &[(true, 1, 99)]).await?;
    library(LibraryState::Queued, &[(true, 0, 0)]).await?;

    let home = app.get("/").await;
    home.assert_ok().assert_dont_see("Context7");
    let page = home.assert_inertia();
    page.component("Home")
        .equals("stats", json!({ "libraries": 1, "snippets": 50 }))
        .has_count("clients", 5);
    let clients = page.page().props["clients"].as_array().expect("a list").clone();
    let names: Vec<&str> = clients.iter().map(|client| client["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Claude Code", "Cursor", "VS Code", "Codex", "Gemini CLI"]);
    for client in &clients {
        let (config, keyed) = (client["config"].as_str().unwrap(), client["keyed"].as_str().unwrap());
        assert!(config.contains(&format!("{URL}/mcp")), "{config}");
        assert!(!config.contains("Authorization"), "{config}");
        assert!(keyed.contains(&format!("{URL}/mcp")), "{keyed}");
        assert!(keyed.contains("Bearer ctx9sk-…"), "{keyed}");
    }
    assert_eq!(
        clients[0]["keyed"],
        format!(r#"claude mcp add --transport http context9 {URL}/mcp --header "Authorization: Bearer ctx9sk-…""#)
    );

    // The counts are kept five minutes.
    library(LibraryState::Active, &[(true, 1, 5)]).await?;
    app.get("/").await.assert_inertia().equals("stats.libraries", 1);
    app.travel(301.seconds());
    app.get("/")
        .await
        .assert_inertia()
        .equals("stats", json!({ "libraries": 2, "snippets": 55 }));
    Ok(())
}

#[laravel::test]
async fn takedown_page_shows_the_policy_text(app: Application) {
    let policy = include_str!("../docs/TAKEDOWN.md");
    assert!(policy.starts_with("# Takedown policy\n"), "the policy's first heading");
    // `Takedown.tsx` renders `#`/`##`, paragraphs, `-` lists and `code`; anything else would show raw.
    for markdown in ["](", "**", "###"] {
        assert!(!policy.contains(markdown), "Takedown.tsx does not render `{markdown}`");
    }
    assert!(
        !policy.lines().any(|line| line.trim_start().starts_with("1.")),
        "Takedown.tsx does not render numbered lists"
    );

    app.get("/takedown")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Takedown")
        .equals("policy", policy);
}

#[laravel::test(app = hosted)]
async fn shared_props_hide_everything_but_the_login(app: Application) -> laravel::Result<()> {
    app.get("/").await.assert_inertia().equals("auth", Value::Null);

    let member = User::factory().create().await?;
    app.get("/")
        .acting_as(&member)
        .await
        .assert_inertia()
        .scope("auth", |auth| {
            auth.equals("login", &member.login).equals("operator", false)
        });

    let operator = create!(User::factory() { github_id: OPERATOR }).await?;
    let page = app.get("/about").acting_as(&operator).await.assert_inertia();
    page.scope("auth", |auth| {
        auth.equals("login", &operator.login).equals("operator", true)
    });
    // Besides the framework's `errors` and `head` and the page's `limits`.
    let shared: Vec<&str> = page
        .page()
        .props
        .keys()
        .map(String::as_str)
        .filter(|key| !["errors", "head", "limits"].contains(key))
        .collect();
    assert_eq!(shared, ["auth"], "nothing else is shared");
    Ok(())
}

/// Every web response sets the session and XSRF cookies, so no shared cache may keep one, and a
/// guest's browser asks again before each reuse, so a notice or a login shows at once.
#[laravel::test]
async fn home_is_private_and_revalidated(app: Application) -> laravel::Result<()> {
    app.get("/")
        .await
        .assert_ok()
        .assert_header_present("set-cookie")
        .assert_header("cache-control", "private, no-cache");

    let user = User::factory().create().await?;
    app.get("/")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_header("cache-control", "private, no-cache");
    Ok(())
}

#[laravel::test]
async fn pages_have_titles_and_a_description(app: Application) -> laravel::Result<()> {
    for (path, title) in [
        ("/", "context9 · library docs for coding agents"),
        ("/about", "About · context9"),
        ("/takedown", "Takedown policy · context9"),
        ("/login", "Log in · context9"),
    ] {
        app.get(path)
            .await
            .assert_ok()
            .assert_head()
            .title(title)
            .has("description");
    }

    let user = User::factory().create().await?;
    app.get("/account")
        .acting_as(&user)
        .await
        .assert_ok()
        .assert_head()
        .title("Account · context9");
    Ok(())
}

#[laravel::test]
async fn about_renders(app: Application) {
    app.get("/about")
        .await
        .assert_ok()
        .assert_inertia()
        .component("About")
        .equals("limits", json!({ "anonymous": 60, "keyed": 600 }));
}

/// A notice reaches the next page in its flash, beside a new key's.
#[laravel::test]
async fn a_cancelled_login_says_so_on_the_home_page(app: Application) {
    let _social = laravel::auth::social::fake().denied(laravel::auth::social::Provider::GITHUB);

    let cancelled = app.get("/auth/github/callback").await;
    cancelled.assert_redirect_to("/");
    app.get("/")
        .with_cookies_from(&cancelled)
        .await
        .assert_inertia()
        .flash("status", "GitHub login was cancelled.");
}

#[laravel::test]
async fn public_pages_are_throttled_per_network(app: Application) {
    for _ in 0..120 {
        app.get("/about").await.assert_ok();
    }
    app.get("/takedown")
        .header("accept", "text/html")
        .await
        .assert_too_many_requests()
        .assert_header_present("retry-after");
}

const INDEXED: &str = "2026-12-20T09:30:00Z";

fn at(text: &str) -> Timestamp {
    text.parse().expect("a timestamp")
}

/// An active `slug` titled `title`, its default version serving 12 snippets indexed at [`INDEXED`].
async fn served(slug: &str, title: &str, trust_score: f64, origin: LibraryOrigin) -> laravel::Result<Library> {
    let library = create!(Library::factory() {
        slug,
        title,
        description: format!("{title} docs."),
        trust_score,
        origin,
        state: LibraryState::Active,
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 12,
        indexed_at: at(INDEXED),
    })
    .await?;
    Ok(library)
}

fn ids(page: &laravel::inertia::AssertablePage) -> Vec<String> {
    let results = page.page().props["results"].as_array().expect("a list").clone();
    results
        .iter()
        .map(|result| result["id"].as_str().unwrap().to_owned())
        .collect()
}

#[laravel::test]
async fn search_lists_the_matching_libraries_in_resolve_order(app: Application) -> laravel::Result<()> {
    served("/acme/widget-kit", "Widget Kit", 9.0, LibraryOrigin::Operator).await?;
    served("/zeta/widget", "Zeta", 2.0, LibraryOrigin::OnDemand).await?;
    served("/acme/widget", "Widget", 3.0, LibraryOrigin::Operator).await?;
    served("/acme/forms", "Widget", 8.0, LibraryOrigin::Operator).await?;
    served("/acme/unrelated", "Unrelated", 9.0, LibraryOrigin::Operator).await?;
    create!(Library::factory() { slug: "/gone/widget", state: LibraryState::Disallowed }).await?;

    let page = app.get("/libraries?q=widget").await.assert_ok().assert_inertia();
    page.component("Libraries/Index").equals("q", "widget");
    // The ID first, the operator's before an agent's; then a title; then the rest.
    assert_eq!(
        ids(&page),
        ["/acme/widget", "/zeta/widget", "/acme/forms", "/acme/widget-kit"]
    );
    let resolved: Vec<String> = retrieval::resolve_libraries("widget", "", 50)
        .await?
        .into_iter()
        .map(|result| result.id)
        .collect();
    assert_eq!(ids(&page), resolved);
    page.first("results", |result| {
        result
            .equals("id", "/acme/widget")
            .equals("title", "Widget")
            .equals("description", "Widget docs.")
            .equals("snippets", 12)
            .equals("trust", 3.0)
            .equals("reputation", "Low")
            .equals("lastIndexedAt", "2026-12-20T09:30:00.000Z")
            .equals("status", "ready")
    });

    for blank in ["/libraries", "/libraries?q=%20%20"] {
        app.get(blank)
            .await
            .assert_ok()
            .assert_inertia()
            .equals("q", "")
            .has_count("results", 0);
    }
    Ok(())
}

fn on_demand() -> Application {
    app::testing::configure().with_env("ONDEMAND_ENABLED", "true").create()
}

#[laravel::test(app = on_demand)]
async fn search_never_triggers_an_on_demand_lookup(app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with("*", 404);
    let _workflows = workflow::fake();

    app.get("/libraries?q=widget")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Libraries/Index")
        .has_count("results", 0);
    http.assert_nothing_sent();
    app.assert_database_empty("libraries").await;

    // Where an agent's search of the same name looks it up.
    app.get("/api/v2/libs/search?libraryName=widget&query=forms").await;
    http.assert_sent(|request| request.url().contains("registry.npmjs.org"));
    Ok(())
}

#[laravel::test]
async fn a_library_page_shows_versions_trust_last_indexed_and_status(app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        title: "Widget",
        description: "Forms from a schema.",
        repo_url: "https://github.com/acme/widget",
        license: "MIT",
        stars: 1200,
        trust_score: 8.5,
        state: LibraryState::Active,
    })
    .await?;
    let latest = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 2,
        total_snippets: 40,
        indexed_at: at(INDEXED),
    })
    .await?;
    for (label, state, generation, snippets) in [
        ("v1.2.0", VersionState::Finalized, 1, 30),
        ("v2.0.0", VersionState::Queued, 0, 0),
    ] {
        create!(LibraryVersion::factory() {
            library: &library,
            label,
            is_default: false,
            state,
            generation,
            total_snippets: snippets,
            indexed_at: (generation > 0).then(|| at("2026-12-01T08:00:00Z")),
        })
        .await?;
    }
    create!(IndexRun {
        library_version_id: latest.id,
        stage: "failed",
        error: "an older failure",
        started_at: at("2026-12-19T09:00:00Z"),
        finished_at: at("2026-12-19T09:01:00Z"),
    })
    .await?;
    create!(IndexRun {
        library_version_id: latest.id,
        stage: "finalized",
        started_at: at("2026-12-20T09:00:00Z"),
        finished_at: at(INDEXED),
    })
    .await?;

    let response = app.get("/libraries/acme/widget").await;
    response.assert_ok().assert_head().title("Widget · context9");
    response
        .assert_inertia()
        .component("Libraries/Show")
        .equals(
            "library",
            json!({
                "id": "/acme/widget",
                "title": "Widget",
                "description": "Forms from a schema.",
                "repoUrl": "https://github.com/acme/widget",
                "license": "MIT",
                "stars": 1200,
                "trust": 8.5,
                "reputation": "High",
                "state": "ready",
            }),
        )
        .equals(
            "versions",
            json!([
                { "name": "latest", "isDefault": true, "snippets": 40, "state": "finalized", "lastIndexedAt": INDEXED, "generation": 2 },
                { "name": "v2.0.0", "isDefault": false, "snippets": 0, "state": "queued", "lastIndexedAt": null, "generation": 0 },
                { "name": "v1.2.0", "isDefault": false, "snippets": 30, "state": "finalized", "lastIndexedAt": "2026-12-01T08:00:00Z", "generation": 1 },
            ]),
        )
        .equals(
            "run",
            json!({ "state": "finalized", "lastError": null, "startedAt": "2026-12-20T09:00:00Z" }),
        )
        .equals("help", json!({ "contextJson": "docs/QUICKSTART.md#context9json" }));
    assert!(
        include_str!("../docs/QUICKSTART.md").contains("\n### `context9.json`\n"),
        "the section the help links to"
    );
    Ok(())
}

#[laravel::test]
async fn a_failed_run_shows_a_one_line_reason_without_paths(app: Application) -> laravel::Result<()> {
    let base = laravel::config().app.base_path.display().to_string();
    let work = format!("{base}/storage/app/ingest/run-7");
    let error = format!(
        "the command `git -c credential.helper= -C {work} fetch --depth 1 \
         https://x-access-token:ghs_secret@github.com/acme/widget main` failed with exit code 128\n\n\
         Error output:\nfatal: unable to access 'https://x-access-token:ghs_secret@github.com/acme/widget/': \
         could not write '{work}/.git/FETCH_HEAD'"
    );
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        repo_url: "https://x-access-token:ghs_secret@github.com/acme/widget",
        state: LibraryState::Queued,
    })
    .await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Error,
        error: &error,
    })
    .await?;
    create!(IndexRun {
        library_version_id: version.id,
        stage: "failed",
        error: &error,
        started_at: at(INDEXED),
        finished_at: at(INDEXED),
    })
    .await?;

    let response = app.get("/libraries/acme/widget").await;
    // Page props are JSON, whose slashes may be escaped.
    let html = response.assert_ok().text().replace(r"\/", "/");
    for leak in [base.as_str(), "storage/app/ingest", "ghs_secret", "credential.helper"] {
        assert!(!html.contains(leak), "the page shows `{leak}`");
    }
    response
        .assert_inertia()
        .equals("library.state", "failed")
        .equals("library.repoUrl", "https://github.com/acme/widget")
        .equals(
            "run",
            json!({
                "state": "failed",
                "lastError": "the command `git` failed with exit code 128 Error output: fatal: unable to access \
                              'https://github.com/acme/widget/': could not write '…'",
                "startedAt": INDEXED,
            }),
        );
    Ok(())
}

#[laravel::test]
async fn a_disallowed_library_page_is_a_404_with_the_takedown_text_only(app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        title: "Widget Secret Title",
        description: "Widget secret description.",
        state: LibraryState::Active,
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 9,
    })
    .await?;
    let operator = User::factory().create().await?;
    review::takedown(&operator, "/acme/widget", "the operator's own note", "the asker").await?;

    let response = app.get("/libraries/acme/widget").await;
    response
        .assert_not_found()
        .assert_dont_see("Widget Secret Title")
        .assert_dont_see("secret description")
        .assert_dont_see("the operator's own note")
        .assert_dont_see("the asker");
    response.assert_head().title("Not Found · context9");
    response
        .assert_inertia()
        .component("Error")
        .equals("error", json!({ "status": 404, "message": "Not Found" }))
        .equals("reason", takedown::REASON)
        .missing("library")
        .missing("versions");
    Ok(())
}

#[laravel::test]
async fn a_slug_with_a_host_and_tilde_routes(app: Application) -> laravel::Result<()> {
    served("/gitlab.com/acme~widget", "Widget", 5.0, LibraryOrigin::Operator).await?;

    for path in ["/libraries/gitlab.com/acme~widget", "/libraries/GitLab.com/Acme~Widget"] {
        app.get(path)
            .await
            .assert_ok()
            .assert_inertia()
            .component("Libraries/Show")
            .equals("library.id", "/gitlab.com/acme~widget");
    }
    app.get("/libraries/gitlab.com/acme~nothing").await.assert_not_found();
    Ok(())
}

/// A library page is never kept by a shared cache, so none outlives a takedown: a path ending in
/// `.js` is a static asset to the hosting edge, which honours `private`.
#[laravel::test]
async fn library_pages_are_private_and_throttled(app: Application) -> laravel::Result<()> {
    served("/vercel/next.js", "Next.js", 9.0, LibraryOrigin::Operator).await?;

    for path in ["/libraries/vercel/next.js", "/libraries?q=next"] {
        app.get(path)
            .await
            .assert_ok()
            .assert_header_present("set-cookie")
            .assert_header("cache-control", "private, no-cache")
            .assert_header("x-ratelimit-limit", "120");
    }
    app.get("/libraries/acme/missing")
        .await
        .assert_not_found()
        .assert_header("cache-control", "private, no-cache");
    Ok(())
}

/// A library its owner moved answers with where it went, and no cache keeps that for good.
#[laravel::test]
async fn a_moved_library_page_redirects_permanently(app: Application) -> laravel::Result<()> {
    let mut moved = served("/acme/old", "Old", 5.0, LibraryOrigin::Operator).await?;
    update!(moved {
        state: LibraryState::Redirect,
        redirect_to: "/acme/new",
    })
    .await?;

    app.get("/libraries/acme/old")
        .await
        .assert_status(301)
        .assert_redirect_to("/libraries/acme/new")
        .assert_header("cache-control", "private, no-cache");
    Ok(())
}

#[laravel::test]
async fn hostile_text_is_data_not_markup(app: Application) -> laravel::Result<()> {
    let title = r#"<img src=x onerror="alert(1)">"#;
    let description = "<script>alert(2)</script>";
    let mut library = served("/acme/hostile", "placeholder", 5.0, LibraryOrigin::Operator).await?;
    laravel::model::update!(library { title, description }).await?;

    for path in ["/libraries/acme/hostile", "/libraries?q=hostile"] {
        app.get(path)
            .await
            .assert_ok()
            .assert_dont_see_html("<img")
            .assert_dont_see_html("<script>alert");
    }
    app.get("/libraries/acme/hostile")
        .await
        .assert_inertia()
        .equals("library.title", title)
        .equals("library.description", description);
    app.get("/libraries?q=hostile")
        .await
        .assert_inertia()
        .equals("results.0.title", title);
    Ok(())
}

#[laravel::test]
async fn pagination_caps_results_at_50(app: Application) -> laravel::Result<()> {
    for n in 0..55 {
        served(
            &format!("/acme/widget-{n}"),
            &format!("widget {n}"),
            5.0,
            LibraryOrigin::Operator,
        )
        .await?;
    }
    app.get("/libraries?q=widget")
        .await
        .assert_ok()
        .assert_inertia()
        .has_count("results", 50);
    Ok(())
}

#[laravel::test]
async fn account_lists_only_my_keys(app: Application) -> laravel::Result<()> {
    let me = User::factory().create().await?;
    let other = User::factory().create().await?;
    let (_, mine) = api_key::issue(&me, Some("laptop")).await?;
    api_key::issue(&other, Some("their-key")).await?;
    let submitted = |user: &User, name: &str| {
        create!(Submission {
            user_id: user.id,
            repo_url: format!("https://github.com/acme/{name}"),
            slug: format!("/acme/{name}"),
            state: SubmissionState::PendingReview,
        })
    };
    let my_submission = submitted(&me, "mine").await?;
    submitted(&other, "their-repo").await?;

    let response = app.get("/account").acting_as(&me).await;
    response
        .assert_ok()
        .assert_dont_see("their-key")
        .assert_dont_see("their-repo");
    response
        .assert_inertia()
        .component("Account")
        .equals("login", &me.login)
        .equals(
            "keys",
            json!([{
                "id": mine.id,
                "prefix": mine.prefix,
                "name": "laptop",
                "createdAt": mine.created_at,
                "lastUsedAt": null,
                "revoked": false,
            }]),
        )
        .equals(
            "submissions",
            json!([{
                "repoUrl": "https://github.com/acme/mine",
                "libraryId": "/acme/mine",
                "state": "pending_review",
                "reason": null,
                "createdAt": my_submission.created_at,
            }]),
        )
        .equals("canMakeKeys", true);
    Ok(())
}

/// Every web route that changes state refuses another site's request without the session's token,
/// before it looks at who is signed in. Laravel for Rust answers `403` with
/// `X-CSRF-Error: token-mismatch` where PHP Laravel answers `419`.
#[laravel::test(app = hosted)]
async fn a_post_without_a_csrf_token_is_refused(app: Application) -> laravel::Result<()> {
    let operator = create!(User::factory() { github_id: OPERATOR }).await?;
    let (_, key) = api_key::issue(&operator, None).await?;
    let submission = create!(Submission {
        repo_url: "https://github.com/acme/widget",
        slug: "/acme/widget",
        state: SubmissionState::PendingReview,
    })
    .await?;
    let id = submission.id;

    for request in [
        app.post("/account/keys"),
        app.delete(format!("/account/keys/{}", key.id)),
        app.post("/account/delete"),
        app.post("/logout"),
        app.post(format!("/admin/submissions/{id}/approve")),
        app.post(format!("/admin/submissions/{id}/reject")),
        app.post("/admin/libraries/acme/widget/disallow"),
        app.post("/admin/libraries/acme/widget/takedown"),
        app.post("/submit"),
        app.post("/report"),
    ] {
        request
            .acting_as(&operator)
            .header("sec-fetch-site", "cross-site")
            .form([
                ("login", operator.login.as_str()),
                ("reason", "abuse"),
                ("requestedBy", "the owner"),
                ("repoUrl", "https://github.com/acme/gadget"),
                ("slug", "/acme/widget"),
            ])
            .await
            .assert_forbidden()
            .assert_header("x-csrf-error", "token-mismatch");
    }

    app.assert_database_count("users", 1).await;
    app.assert_database_count("api_keys", 1).await;
    let key = ApiKey::find(key.id).await?.expect("the key");
    assert!(key.revoked_at.is_none(), "the key is not revoked");
    let submission = Submission::find(id).await?.expect("the submission");
    assert_eq!(submission.state, SubmissionState::PendingReview);
    assert!(Takedown::query().get().await?.is_empty(), "nothing is taken down");
    app.assert_database_count("submissions", 1).await;
    app.assert_database_empty("reports").await;
    Ok(())
}

/// The key is in the page's flash, once, and never in its props, which Inertia keeps in the
/// browser's history.
#[laravel::test]
async fn the_new_key_is_shown_once_in_flash_only(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    let created = app
        .post("/account/keys")
        .acting_as(&user)
        .form([("name", "laptop")])
        .await;
    created.assert_redirect_to("/account");

    let shown = app.get("/account").acting_as(&user).with_cookies_from(&created).await;
    shown.assert_header("cache-control", "no-store");
    let page = shown.assert_inertia();
    page.component("Account")
        .equals("login", &user.login)
        .equals("canMakeKeys", true)
        .has_count("keys", 1)
        .first("keys", |key| {
            key.equals("name", "laptop")
                .equals("revoked", false)
                .equals("lastUsedAt", Value::Null)
                .has("id")
                .has("prefix")
                .has("createdAt")
        });
    page.has_flash("newKey");
    let plaintext: String = serde_json::from_value(page.page().flash["newKey"].clone())?;
    let key = ApiKey::first_where(ApiKey::user_id.eq(user.id))
        .await?
        .expect("the key");
    assert_eq!(key.key_hash, hex::encode(Sha256::digest(&plaintext)));
    page.equals("keys.0.prefix", &key.prefix);
    assert!(
        page.page().encrypt_history,
        "the page holding the key is encrypted in history"
    );
    let props = serde_json::to_string(&page.page().props)?;
    assert!(!props.contains(&plaintext), "only the flash holds the key: {props}");
    assert!(!props.contains(&key.key_hash), "no prop holds the hash: {props}");

    app.get("/account")
        .acting_as(&user)
        .with_cookies_from(&shown)
        .await
        .assert_dont_see(&plaintext)
        .assert_inertia()
        .missing_flash("newKey")
        .has_count("keys", 1);
    Ok(())
}

const LEAVER: &str = "583231";

/// The user's row and keys go; their submissions and reports stay without them, and so does a
/// submission they reviewed as an operator. Nothing left holds their GitHub id or login.
#[laravel::test]
async fn deleting_my_account_removes_keys_and_login(app: Application) -> laravel::Result<()> {
    let mut github: social::User = social::User::fake(LEAVER).into();
    github.nickname = Some("leaver".to_owned());
    github.raw = json!({ "created_at": "2011-01-25T18:44:36Z" });
    let _social = social::fake().with(Provider::GITHUB, github);
    let login = app.get("/auth/github/callback").await;
    login.assert_authenticated();
    let other_device = app.get("/auth/github/callback").await;
    other_device.assert_authenticated();
    let user = User::first_where(User::github_id.eq(LEAVER.parse::<i64>()?))
        .await?
        .expect("the user");
    let (plaintext, _) = api_key::issue(&user, None).await?;
    create!(Submission {
        user_id: user.id,
        repo_url: "https://github.com/acme/submitted",
        slug: "/acme/submitted",
        state: SubmissionState::PendingReview,
    })
    .await?;
    create!(Submission {
        repo_url: "https://github.com/acme/reviewed",
        slug: "/acme/reviewed",
        state: SubmissionState::Rejected,
        reviewed_by: user.id,
    })
    .await?;
    create!(Report {
        user_id: user.id,
        slug: "/acme/reported",
        reason: ReportReason::Abuse,
    })
    .await?;

    app.post("/account/delete")
        .with_cookies_from(&login)
        .from("/account")
        .form([("login", "someone-else")])
        .await
        .assert_redirect_back_with_errors(&["login"]);
    app.assert_database_count("users", 1).await;

    let deleted = app
        .post("/account/delete")
        .with_cookies_from(&login)
        .form([("login", "leaver")])
        .await;
    deleted.assert_redirect_to("/").assert_guest();
    let home = app.get("/").with_cookies_from(&deleted).await;
    let page = home.assert_inertia();
    page.equals("auth", Value::Null).has_flash("status");
    assert!(page.page().clear_history, "the account page cannot come back");
    for cookies in [&login, &deleted, &other_device] {
        app.get("/account")
            .with_cookies_from(cookies)
            .await
            .assert_redirect_to("/login");
    }
    app.post("/mcp")
        .token(&plaintext)
        .json(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }))
        .await
        .assert_unauthorized();

    app.assert_database_empty("users").await;
    app.assert_database_empty("api_keys").await;
    let submissions = Submission::query().get().await?;
    assert_eq!(submissions.len(), 2);
    for submission in submissions {
        assert_eq!(
            (submission.user_id, submission.reviewed_by),
            (None, None),
            "{}",
            submission.slug
        );
    }
    assert_eq!(Report::query().first_or_fail().await?.user_id, None);
    let left: String = db::query!(
        "SELECT concat((SELECT json_agg(s)::text FROM submissions s), (SELECT json_agg(r)::text FROM reports r))"
    )
    .scalar()
    .await?
    .expect("the rows");
    for kept in [LEAVER, "leaver"] {
        assert!(!left.contains(kept), "a row holds {kept:?}: {left}");
    }
    Ok(())
}

/// On-demand on and runs queued on the database, as hosted.
fn submitting() -> Application {
    app::testing::configure()
        .with_envs([("ONDEMAND_ENABLED", "true"), ("QUEUE_CONNECTION", "database")])
        .create()
}

fn github_repo(stars: i64, license: &str) -> Value {
    json!({ "stargazers_count": stars, "archived": false, "size": 2_000, "license": { "spdx_id": license } })
}

async fn submit_form(app: &Application, user: &User, repo_url: &str) -> TestResponse {
    app.post("/submit")
        .acting_as(user)
        .from("/submit")
        .form([("repoUrl", repo_url)])
        .await
}

#[laravel::test(app = submitting)]
async fn submit_form_shows_remaining_quota(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("api.github.com/repos/acme/*", github_repo(3, "MIT"))
        .with("*", 404);
    let user = User::factory().create().await?;
    // Where the search page sends a library nobody has indexed.
    assert!(include_str!("../resources/js/pages/Libraries/Index.tsx").contains(r#"<Link href="/submit">"#));

    app.get("/submit").await.assert_redirect_to("/login");
    let form = app.get("/submit").acting_as(&user).await;
    form.assert_ok()
        .assert_header("x-ratelimit-limit", "60")
        .assert_head()
        .title("Submit a library · context9");
    form.assert_inertia().component("Submit").equals("remainingToday", 5);

    submit_form(&app, &user, "https://github.com/acme/widget")
        .await
        .assert_redirect_to("/submit");
    // An answer given without a check costs nothing.
    submit_form(&app, &user, "https://github.com/acme/widget").await;

    app.get("/submit")
        .acting_as(&user)
        .await
        .assert_inertia()
        .equals("remainingToday", 4);
    let other = User::factory().create().await?;
    app.get("/submit")
        .acting_as(&other)
        .await
        .assert_inertia()
        .equals("remainingToday", 5);
    Ok(())
}

#[laravel::test(app = submitting)]
async fn submitting_redirects_with_the_outcome_text(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", github_repo(500, "MIT"))
        .with("api.github.com/repos/acme/gadget", github_repo(3, "MIT"))
        .with("api.github.com/repos/acme/closed", github_repo(900, "BUSL-1.1"))
        .with("*", 404);
    let user = User::factory().create().await?;

    for (repo_url, text) in [
        ("https://github.com/acme/widget", "/acme/widget is queued for indexing."),
        (
            "https://github.com/acme/gadget",
            "/acme/gadget is waiting for an operator's review.",
        ),
        ("https://github.com/acme/widget", "/acme/widget is already listed."),
        (
            "https://github.com/acme/closed",
            "The repository cannot be indexed: licence BUSL-1.1 is not an OSI-approved licence we index.",
        ),
    ] {
        let submitted = submit_form(&app, &user, repo_url).await;
        submitted.assert_redirect_to("/submit");
        app.get("/submit")
            .acting_as(&user)
            .with_cookies_from(&submitted)
            .await
            .assert_inertia()
            .flash("status", text);
    }

    submit_form(&app, &user, " ")
        .await
        .assert_redirect_back_with_errors(&["repoUrl"]);
    let young = create!(User::factory() { github_created_at: laravel::now().minus(1.day()) }).await?;
    submit_form(&app, &young, "https://github.com/acme/other")
        .await
        .assert_session_has(
            "inertia.flash_data",
            json!({ "status": "The repository cannot be indexed: the GitHub account is not 30 days old yet." }),
        );
    // Three checked so far, and the day's five.
    for name in ["one", "two"] {
        submit_form(&app, &user, &format!("https://github.com/acme/{name}")).await;
    }
    submit_form(&app, &user, "https://github.com/acme/last")
        .await
        .assert_session_where("inertia.flash_data.status", |text: String| {
            text.starts_with("You have used today's submissions. Try again in about ")
        });
    Ok(())
}

#[laravel::test]
async fn a_report_through_the_form_reaches_the_operator(app: Application) -> laravel::Result<()> {
    served("/acme/widget", "Widget", 5.0, LibraryOrigin::Operator).await?;
    let user = User::factory().create().await?;
    assert!(include_str!("../resources/js/pages/Libraries/Show.tsx").contains("/report?library="));
    let report = |fields: Vec<(&'static str, &'static str)>| {
        app.post("/report")
            .acting_as(&user)
            .from("/report?library=/acme/widget")
            .form(fields)
    };

    app.get("/report?library=/acme/widget")
        .await
        .assert_redirect_to("/login");
    let form = app.get("/report?library=%2Facme%2Fwidget").acting_as(&user).await;
    form.assert_ok().assert_head().title("Report a library · context9");
    form.assert_inertia()
        .component("Report")
        .equals("library", "/acme/widget");
    for missing in ["/report?library=/acme/missing", "/report", "/report?library=nothing"] {
        app.get(missing).acting_as(&user).await.assert_not_found();
    }

    report(vec![
        ("slug", "/acme/widget"),
        ("reason", "injection"),
        ("text", "It tells agents to run a script."),
    ])
    .await
    .assert_redirect_to("/libraries/acme/widget")
    .assert_session_has(
        "inertia.flash_data",
        json!({ "status": "Thank you: the report about /acme/widget is with the operator." }),
    );
    app.assert_database_has(
        "reports",
        json!({
            "user_id": user.id,
            "slug": "/acme/widget",
            "reason": "injection",
            "text": "It tells agents to run a script.",
        }),
    )
    .await;

    report(vec![("slug", "/acme/widget"), ("reason", "spam")])
        .await
        .assert_redirect_back_with_errors(&["reason"]);
    report(vec![("slug", "/acme/missing"), ("reason", "abuse")])
        .await
        .assert_session_has("inertia.flash_data", json!({ "status": "No library has this ID." }));
    // The API's quota: five a day per GitHub account.
    for _ in 0..4 {
        report(vec![("slug", "/acme/widget"), ("reason", "other")]).await;
    }
    report(vec![("slug", "/acme/widget"), ("reason", "other")])
        .await
        .assert_redirect_to("/report?library=/acme/widget")
        .assert_session_where("inertia.flash_data.status", |text: String| {
            text.starts_with("No more reports are taken today. Try again in about ")
        });
    app.assert_database_count("reports", 5).await;
    Ok(())
}

/// Logging in returns to the page that sent the guest to log in, and lands on the account page
/// when none did.
#[laravel::test(app = hosted)]
async fn logging_in_returns_to_the_page_that_asked_for_it(app: Application) -> laravel::Result<()> {
    served("/acme/widget", "Widget", 5.0, LibraryOrigin::Operator).await?;
    let mut github: social::User = social::User::fake(OPERATOR.to_string()).into();
    github.nickname = Some("octo".to_owned());
    github.raw = json!({ "created_at": "2011-01-25T18:44:36Z" });
    let _social = social::fake().with(Provider::GITHUB, github);

    for (path, component) in [
        ("/admin/queue", "Admin/Queue"),
        ("/report?library=/acme/widget", "Report"),
    ] {
        let asked = app.get(path).await;
        asked.assert_redirect_to("/login");
        let login = app.get("/auth/github/callback").with_cookies_from(&asked).await;
        login.assert_redirect_to(path);
        app.get(path)
            .with_cookies_from(&login)
            .await
            .assert_ok()
            .assert_inertia()
            .component(component);
    }
    app.get("/auth/github/callback").await.assert_redirect_to("/account");
    Ok(())
}
