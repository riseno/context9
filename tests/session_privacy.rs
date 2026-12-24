use laravel::db;
use laravel::testing::prelude::*;

const TEST_IP: [u8; 4] = [203, 0, 113, 9];
const TEST_USER_AGENT: &str = "Mozilla/5.0 Test Browser";

async fn assert_no_session_row_contains_ip() -> laravel::Result<()> {
    let all_columns: Vec<String> = db::query!(
        "SELECT id::text || '|' || coalesce(user_id::text, '') || '|' || \
         coalesce(ip_address, '') || '|' || coalesce(user_agent, '') || '|' || \
         payload || '|' || last_activity::text AS row_text \
         FROM sessions"
    )
    .select()
    .await?
    .iter()
    .map(|row| row.try_get("row_text"))
    .collect::<laravel::Result<_>>()?;

    for column_text in &all_columns {
        assert!(
            !column_text.contains("203.0.113.9"),
            "No column should contain the IP address, found in: {}",
            column_text
        );
    }
    Ok(())
}

fn with_database_sessions() -> Application {
    app::testing::configure()
        .with_envs([("SESSION_DRIVER", "database"), ("SESSION_ENCRYPT", "false")])
        .create()
}

#[laravel::test(app = with_database_sessions)]
async fn a_session_row_holds_no_address_or_user_agent(app: Application) -> laravel::Result<()> {
    // Make a request that creates a session
    app.get("/")
        .with_ip(TEST_IP)
        .header("User-Agent", TEST_USER_AGENT)
        .await
        .assert_ok();

    // Assert the sessions table has exactly one row
    app.assert_database_count("sessions", 1).await;

    // Assert ip_address and user_agent are NULL
    let ip_address: Option<Option<String>> = db::query!("SELECT ip_address FROM sessions LIMIT 1").scalar().await?;
    let user_agent: Option<Option<String>> = db::query!("SELECT user_agent FROM sessions LIMIT 1").scalar().await?;
    assert_eq!(ip_address, Some(None), "ip_address should be NULL");
    assert_eq!(user_agent, Some(None), "user_agent should be NULL");

    assert_no_session_row_contains_ip().await
}

fn with_database_sessions_and_github() -> Application {
    app::testing::configure()
        .with_envs([
            ("GITHUB_CLIENT_ID", "the-client-id"),
            ("GITHUB_CLIENT_SECRET", "the-client-secret"),
            ("SESSION_DRIVER", "database"),
            ("SESSION_ENCRYPT", "false"),
        ])
        .create()
}

#[laravel::test(app = with_database_sessions_and_github)]
async fn a_signed_in_session_holds_no_address(app: Application) -> laravel::Result<()> {
    use app::models::User;
    use laravel::auth::social::{self, Provider};

    let mut octocat: social::User = social::User::fake("583231").into();
    octocat.nickname = Some("octocat".to_owned());
    let social = social::fake().with(Provider::GITHUB, octocat);

    // Complete the OAuth flow with a specific IP and User-Agent
    app.get("/auth/github/redirect")
        .with_ip(TEST_IP)
        .header("User-Agent", TEST_USER_AGENT)
        .await
        .assert_redirect();
    social.assert_redirected(Provider::GITHUB);
    app.get("/auth/github/callback")
        .with_ip(TEST_IP)
        .header("User-Agent", TEST_USER_AGENT)
        .await
        .assert_redirect_to("/account")
        .assert_authenticated();

    // Assert we have a user
    app.assert_database_count("users", 1).await;
    let user = User::first_where(User::github_id.eq(583231))
        .await?
        .expect("user exists");

    // Assert the sessions table has a row with the user_id
    let user_id: Option<i64> = db::query!("SELECT user_id FROM sessions WHERE user_id IS NOT NULL LIMIT 1")
        .scalar()
        .await?;
    assert_eq!(user_id, Some(user.id as i64));

    let ip_address: Option<Option<String>> =
        db::query!("SELECT ip_address FROM sessions WHERE user_id IS NOT NULL LIMIT 1")
            .scalar()
            .await?;
    let user_agent: Option<Option<String>> =
        db::query!("SELECT user_agent FROM sessions WHERE user_id IS NOT NULL LIMIT 1")
            .scalar()
            .await?;

    assert_eq!(ip_address, Some(None), "ip_address should be NULL");
    assert_eq!(user_agent, Some(None), "user_agent should be NULL");

    assert_no_session_row_contains_ip().await
}
