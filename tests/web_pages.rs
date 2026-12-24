use app::models::{Library, LibraryState, LibraryVersion, User, VersionState};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::Value;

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
async fn a_guests_home_is_private_and_revalidated(app: Application) -> laravel::Result<()> {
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
        .assert_header_missing("cache-control");
    Ok(())
}

#[laravel::test]
async fn pages_have_titles_and_a_description(app: Application) -> laravel::Result<()> {
    for (path, title) in [
        ("/", "context9 · library docs for coding agents"),
        ("/about", "About · context9"),
        ("/takedown", "Takedown policy · context9"),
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
