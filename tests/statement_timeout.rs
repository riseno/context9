//! The web server's statements are cancelled past `DB_WEB_STATEMENT_TIMEOUT_MS`; everything else's
//! run to the end.

mod support;

use std::time::{Duration, Instant};

use app::config::production;
use app::models::{Takedown, User};
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use support::logs::Logs;
use support::{fake_embeddings, seed_demo};

/// The server as `main` builds it, its limit cut to a second.
fn web() -> Application {
    app::bound_statements(app::testing::configure().with_env("OPERATOR_GITHUB_IDS", "4242"))
        .with_env("DB_WEB_STATEMENT_TIMEOUT_MS", "1000")
        .create()
}

#[laravel::test(app = web)]
async fn a_slow_query_is_cancelled_and_answered_as_a_clean_error(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    // Every read of the libraries takes three seconds.
    db::query!("ALTER TABLE libraries RENAME TO libraries_kept")
        .statement()
        .await?;
    db::query!("CREATE VIEW libraries AS SELECT l.* FROM libraries_kept l, pg_sleep(3)")
        .statement()
        .await?;
    let logs = Logs::default();
    let _capture = tracing::subscriber::set_default(logs.clone());
    let started = Instant::now();

    let response = app
        .get("/api/v2/context?libraryId=/acme/demo&query=a-secret-question")
        .await;

    assert!(started.elapsed() < Duration::from_millis(2500), "not waited out");
    response.assert_status(503);
    assert!(response.header("retry-after").is_some());
    assert_eq!(response.json()["error"], "timeout");
    assert!(!logs.text().contains("a-secret-question"), "{}", logs.text());
    Ok(())
}

/// A takedown deletes a whole library's snippets, which may take longer than a query may.
#[laravel::test(app = web)]
async fn a_takedown_is_not_cut_short(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    db::query!(
        "CREATE FUNCTION slow_delete() RETURNS trigger LANGUAGE plpgsql
         AS 'BEGIN PERFORM pg_sleep(2); RETURN NULL; END'"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TRIGGER slow_delete BEFORE DELETE ON documents FOR EACH STATEMENT EXECUTE FUNCTION slow_delete()"
    )
    .statement()
    .await?;
    let operator = create!(User::factory() { github_id: 4242 }).await?;

    app.post("/admin/takedowns")
        .acting_as(&operator)
        .json(json!({ "libraryId": "/acme/demo", "reason": "asked", "requestedBy": "owner" }))
        .await
        .assert_successful();
    assert!(Takedown::covers("/acme/demo", "").await?);
    Ok(())
}

#[test]
fn only_the_web_server_is_bounded() {
    for serving in [&[][..], &["serve"], &["serve", "--port=80"]] {
        assert!(production::serves_web(serving), "{serving:?}");
    }
    for other in ["migrate", "queue:work", "schedule:work", "backup:run", "tinker"] {
        assert!(!production::serves_web(&[other]), "{other}");
    }
}
