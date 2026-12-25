use std::net::Ipv6Addr;

use app::models::User;
use app::social::GitHub;
use laravel::auth::social::{self, Driver, Provider};
use laravel::db;
use laravel::http::client::{self, reqwest::Url};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;

const TOKEN: &str = "gho_the_access_token_0123456789";

/// The app with a GitHub OAuth client, and sessions in the `sessions` table as plain JSON.
fn with_github_client() -> Application {
    app::testing::configure()
        .with_envs([
            ("GITHUB_CLIENT_ID", "the-client-id"),
            ("GITHUB_CLIENT_SECRET", "the-client-secret"),
            ("SESSION_DRIVER", "database"),
            ("SESSION_ENCRYPT", "false"),
        ])
        .create()
}

/// A GitHub user as `social::fake()` hands it to the callback; `FakeUser` sets no login.
fn github_user(id: &str, login: &str) -> social::User {
    let mut user: social::User = social::User::fake(id).into();
    user.nickname = Some(login.to_owned());
    user
}

fn query_value(url: &str, name: &str) -> Option<String> {
    Url::parse(url)
        .expect("a URL")
        .query_pairs()
        .find_map(|(key, value)| (key == name).then(|| value.into_owned()))
}

#[laravel::test]
async fn login_creates_a_user_with_only_id_and_login(app: Application) -> laravel::Result<()> {
    let mut octocat: social::User = social::User::fake("583231")
        .name("The Octocat")
        .verified_email("octocat@github.com")
        .into();
    octocat.nickname = Some("octocat".to_owned());
    octocat.avatar = Some("https://avatars.githubusercontent.com/u/583231".to_owned());
    let social = social::fake().with(Provider::GITHUB, octocat);

    app.get("/auth/github/redirect").await.assert_redirect();
    social.assert_redirected(Provider::GITHUB);
    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/account")
        .assert_authenticated();

    app.assert_database_count("users", 1).await;
    app.assert_database_has("users", json!({ "github_id": 583231, "login": "octocat" }))
        .await;
    let mut columns: Vec<String> = db::query!(
        "SELECT column_name::text AS name FROM information_schema.columns \
         WHERE table_schema = current_schema() AND table_name = 'users'"
    )
    .select()
    .await?
    .iter()
    .map(|row| row.try_get("name"))
    .collect::<laravel::Result<_>>()?;
    columns.sort();
    assert_eq!(
        columns,
        [
            "created_at",
            "github_created_at",
            "github_id",
            "id",
            "login",
            "password",
            "remember_token",
            "updated_at"
        ],
        "no email, name or avatar column"
    );
    Ok(())
}

#[laravel::test]
async fn a_returning_login_updates_the_login(app: Application) -> laravel::Result<()> {
    let social = social::fake().with(Provider::GITHUB, github_user("42", "old-login"));
    app.get("/auth/github/callback").await.assert_redirect_to("/account");
    let user = User::first_where(User::github_id.eq(42)).await?.expect("the user");

    let _social = social.with(Provider::GITHUB, github_user("42", "new-login"));
    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/account")
        .assert_authenticated_as(&user);

    app.assert_database_count("users", 1).await;
    app.assert_database_has("users", json!({ "id": user.id, "github_id": 42, "login": "new-login" }))
        .await;
    Ok(())
}

#[laravel::test]
async fn denied_goes_home_with_a_message(app: Application) {
    let _social = social::fake().denied(Provider::GITHUB);

    app.get("/auth/github/callback")
        .await
        .assert_redirect_to("/")
        .assert_session_has("inertia.flash_data", json!({ "status": "GitHub login was cancelled." }))
        .assert_guest();
    app.assert_database_empty("users").await;
}

/// The whole login without `social::fake()`: GitHub's token endpoint and API are faked instead,
/// so the framework's own session handling and the driver run as in production.
#[laravel::test(app = with_github_client)]
async fn no_token_is_stored(app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "https://github.com/login/oauth/access_token",
            json!({ "access_token": TOKEN, "token_type": "bearer", "scope": "" }),
        )
        .with(
            "https://api.github.com/user",
            json!({
                "id": 583231,
                "login": "octocat",
                "name": "The Octocat",
                "email": "octocat@github.com",
                "avatar_url": "https://avatars.githubusercontent.com/u/583231",
                "created_at": "2011-01-25T18:44:36Z",
            }),
        )
        .prevent_stray_requests();

    let redirect = app.get("/auth/github/redirect").await;
    let state = query_value(redirect.header("location").expect("a redirect"), "state").expect("a state");
    app.get(format!("/auth/github/callback?code=the-code&state={state}"))
        .with_cookies_from(&redirect)
        .await
        .assert_redirect_to("/account")
        .assert_authenticated();

    http.assert_sent_count(2);
    http.assert_sent(|request| {
        request.url() == "https://api.github.com/user"
            && request.has_header("authorization", &format!("Bearer {TOKEN}"))
            && request.header("user-agent").is_some()
    });
    let user = User::first_where(User::github_id.eq(583231)).await?.expect("the user");
    assert_eq!(user.login, "octocat");
    assert_eq!(user.github_created_at, Some("2011-01-25T18:44:36Z".parse()?));

    let row: String = db::query!("SELECT row_to_json(users)::text FROM users")
        .scalar()
        .await?
        .expect("a row");
    let sessions: String = db::query!("SELECT string_agg(payload, ' ') FROM sessions")
        .scalar()
        .await?
        .expect("a session");
    // The session does keep the callback URL as `_previous.url`: its code and state are spent.
    for private in [
        TOKEN,
        "The Octocat",
        "octocat@github.com",
        "avatars.githubusercontent.com",
    ] {
        assert!(!row.contains(private), "the users row holds {private:?}: {row}");
        assert!(!sessions.contains(private), "the session holds {private:?}: {sessions}");
    }
    Ok(())
}

#[laravel::test]
async fn a_new_account_is_marked_too_young_for_keys_until_30_days(app: Application) -> laravel::Result<()> {
    let created = laravel::now().minus(5.days()).timestamp();
    let created_at = created.strftime("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut newcomer = github_user("7", "newcomer");
    newcomer.raw = json!({ "created_at": created_at });
    let _social = social::fake().with(Provider::GITHUB, newcomer);

    app.get("/auth/github/callback").await.assert_redirect_to("/account");

    let user = User::first_where(User::github_id.eq(7)).await?.expect("the user");
    assert_eq!(user.github_created_at, Some(created_at.parse::<Timestamp>()?));
    assert!(!user.old_enough_for_keys(), "5 days old");
    app.travel(24.days());
    assert!(!user.old_enough_for_keys(), "29 days old");
    app.travel(2.days());
    assert!(user.old_enough_for_keys(), "31 days old");
    Ok(())
}

#[laravel::test]
async fn logout_ends_the_session(app: Application) {
    let _social = social::fake().with(Provider::GITHUB, github_user("9", "leaver"));
    let login = app.get("/auth/github/callback").await;
    login.assert_authenticated();

    app.post("/logout")
        .with_cookies_from(&login)
        .await
        .assert_redirect_to("/")
        .assert_guest();
    app.get("/").with_cookies_from(&login).await.assert_guest();
}

#[laravel::test(app = with_github_client)]
async fn the_driver_requests_no_scopes(app: Application) {
    assert!(GitHub.scopes().is_empty());

    let response = app.get("/auth/github/redirect").await;
    let location = response.header("location").expect("a redirect to GitHub");
    assert!(
        location.starts_with("https://github.com/login/oauth/authorize?"),
        "{location}"
    );
    assert_eq!(query_value(location, "scope").as_deref(), Some(""), "{location}");
    assert_eq!(query_value(location, "client_id").as_deref(), Some("the-client-id"));
    assert!(
        query_value(location, "redirect_uri").is_some_and(|uri| uri.ends_with("/auth/github/callback")),
        "{location}"
    );
}

/// Counted per client network, as every other limit is: two /64s of one IPv6 /48 share the 10.
#[laravel::test]
async fn the_login_routes_are_throttled(app: Application) {
    let _social = social::fake();
    let in_one_48 = [
        Ipv6Addr::new(0x2001, 0xdb8, 1, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x2001, 0xdb8, 1, 0xffff, 0, 0, 0, 1),
    ];

    for ip in in_one_48.iter().cycle().take(10) {
        app.get("/auth/github/redirect").with_ip(*ip).await.assert_redirect();
    }
    for ip in in_one_48 {
        app.get("/auth/github/redirect")
            .with_ip(ip)
            .await
            .assert_too_many_requests();
    }
    app.get("/auth/github/redirect")
        .with_ip(Ipv6Addr::new(0x2001, 0xdb8, 2, 0, 0, 0, 0, 1))
        .await
        .assert_redirect();
}

#[laravel::test]
async fn guests_are_sent_to_login(app: Application) {
    for path in ["/account", "/admin/reports"] {
        app.get(path).await.assert_redirect_to("/login");
    }
    app.get("/login").await.assert_ok().assert_inertia().component("Login");
}

/// As hosted: `APP_URL` is `https://` (a production start refuses anything else), and the edge
/// ends TLS and sends the request on over plain HTTP with `X-Forwarded-Proto: https`.
fn behind_a_tls_edge() -> Application {
    app::testing::configure()
        .with_env("APP_URL", "https://context9.example.com")
        .create()
}

#[laravel::test(app = behind_a_tls_edge)]
async fn the_session_cookie_is_httponly_secure_and_lax(app: Application) {
    let response = app
        .get("http://context9.example.com/about")
        .header("x-forwarded-proto", "https")
        .await;
    response.assert_ok();
    let set_cookies: Vec<&str> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();
    let attributes = |name: &str| -> Vec<String> {
        let cookie = set_cookies
            .iter()
            .find(|cookie| cookie.starts_with(&format!("{name}=")))
            .unwrap_or_else(|| panic!("no {name} cookie in {set_cookies:?}"));
        cookie
            .split(';')
            .skip(1)
            .map(|attribute| attribute.trim().to_ascii_lowercase())
            .collect()
    };

    let session = attributes(&laravel::config().session.cookie);
    for attribute in ["httponly", "secure", "samesite=lax"] {
        assert!(
            session.iter().any(|set| set == attribute),
            "the session cookie lacks {attribute}: {session:?}"
        );
    }
    // Inertia reads this one to send its token back as `X-XSRF-TOKEN`, so it is not `HttpOnly`.
    let xsrf = attributes("XSRF-TOKEN");
    for attribute in ["secure", "samesite=lax"] {
        assert!(
            xsrf.iter().any(|set| set == attribute),
            "XSRF-TOKEN lacks {attribute}: {xsrf:?}"
        );
    }
    assert!(!xsrf.iter().any(|set| set == "httponly"), "{xsrf:?}");
}

#[path = "../database/migrations/2026_12_30_100000_users_for_github.rs"]
mod users_for_github;

#[laravel::test]
async fn the_migration_refuses_a_table_with_users(app: Application) -> laravel::Result<()> {
    User::factory().create().await?;

    let refused = laravel::db::transaction(async |tx| users_for_github::migrate(tx).await).await;

    let error = refused.expect_err("a users row stops the migration");
    assert!(error.to_string().contains("1 row"), "{error}");
    app.assert_database_count("users", 1).await;
    Ok(())
}
