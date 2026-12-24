mod support;

use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use app::http::guards::{ApiKeys, KeyId};
use app::models::api_key::{self, KeyError};
use app::models::{ApiKey, User};
use laravel::auth::Authenticate;
use laravel::auth::social::{self, Provider};
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use support::{fake_embeddings, seed_demo};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

const SEARCH: &str = "/api/v2/libs/search?libraryName=demo&query=routing";
const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";

/// Every keyed route on, feedback included, and two keyed routes of the test's own: one that
/// answers who the caller is, one that fails, for the debug page.
fn with_feedback() -> Application {
    app::testing::configure()
        .with_env("FEEDBACK_ENABLED", "true")
        .with_routing(|routing, _| {
            routing.api(|route| {
                let key = || Authenticate::via::<ApiKeys>().optional();
                route.get("/v2/caller", caller).middleware(key());
                route.get("/v2/fails", fails).middleware(key());
            });
        })
        .create()
}

async fn caller(request: Request) -> laravel::Result<String> {
    let user: Option<User> = request.user().await?;
    Ok(format!(
        "{:?} {:?}",
        user.map(|user| user.id),
        request.extension::<KeyId>()
    ))
}

async fn fails() -> laravel::Result<&'static str> {
    Err(laravel::Error::msg("the handler failed"))
}

fn mcp_list() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })
}

fn rating() -> Value {
    json!({ "libraryId": "/acme/demo", "score": 4, "comment": "Covers routing." })
}

const ROUTES: [&str; 4] = ["search", "context", "feedback", "mcp"];

/// A keyed route, called with `token`.
async fn call(app: &Application, route: &str, token: &str) -> TestResponse {
    match route {
        "search" => app.get(SEARCH).token(token).await,
        "context" => app.get(CONTEXT).token(token).await,
        "feedback" => app.post("/api/v2/feedback").token(token).json(rating()).await,
        "mcp" => app.post("/mcp").token(token).json(mcp_list()).await,
        _ => unreachable!("no keyed route {route}"),
    }
}

/// Each keyed route, called with `token`.
async fn call_each(app: &Application, token: &str) -> Vec<(&'static str, TestResponse)> {
    let mut responses = Vec::new();
    for route in ROUTES {
        responses.push((route, call(app, route, token).await));
    }
    responses
}

fn sha256_hex(text: &str) -> String {
    hex::encode(Sha256::digest(text))
}

async fn reload(key: &ApiKey) -> laravel::Result<ApiKey> {
    Ok(ApiKey::find(key.id).await?.expect("the key"))
}

#[laravel::test]
async fn a_key_is_stored_only_as_a_hash(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;

    let (plaintext, key) = api_key::issue(&user, Some("laptop")).await?;

    let secret = plaintext.strip_prefix("ctx9sk-").expect("the ctx9sk- prefix");
    assert_eq!(secret.len(), 43, "{plaintext}");
    assert!(
        secret
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "base64url: {plaintext}"
    );
    assert_eq!(key.key_hash, sha256_hex(&plaintext));
    assert_eq!(key.prefix, &secret[..8]);
    assert_eq!(key.name.as_deref(), Some("laptop"));
    let row: String = db::query!("SELECT row_to_json(api_keys)::text FROM api_keys")
        .scalar()
        .await?
        .expect("a row");
    assert!(!row.contains(secret), "the row holds the key: {row}");
    assert!(row.contains(&sha256_hex(&plaintext)), "{row}");

    let (other, _) = api_key::issue(&user, None).await?;
    assert_ne!(other, plaintext);
    app.assert_database_count("api_keys", 2).await;
    Ok(())
}

#[laravel::test]
async fn the_plaintext_is_shown_once(app: Application) -> laravel::Result<()> {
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
    assert_eq!(key.key_hash, sha256_hex(&plaintext));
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
        .assert_inertia()
        .missing_flash("newKey")
        .has_count("keys", 1);
    Ok(())
}

#[laravel::test]
async fn logging_out_clears_the_history(app: Application) -> laravel::Result<()> {
    let mut github_user: social::User = social::User::fake("12").into();
    github_user.nickname = Some("leaver".to_owned());
    let _social = social::fake().with(Provider::GITHUB, github_user);
    let login = app.get("/auth/github/callback").await;
    let logout = app.post("/logout").with_cookies_from(&login).await;
    logout.assert_redirect_to("/");

    let home = app.get("/").with_cookies_from(&logout).await;
    assert!(
        home.assert_inertia().page().clear_history,
        "the account page cannot come back"
    );
    Ok(())
}

#[laravel::test]
async fn at_most_three_active_keys(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    for _ in 0..3 {
        api_key::issue(&user, None).await?;
    }

    let refused = api_key::issue(&user, None).await.expect_err("a fourth key");
    assert!(
        matches!(refused.downcast_ref::<KeyError>(), Some(KeyError::TooMany)),
        "{refused}"
    );
    app.post("/account/keys")
        .acting_as(&user)
        .from("/account")
        .form([("name", "fourth")])
        .await
        .assert_redirect_back_with_errors(&["key"]);
    app.assert_database_count("api_keys", 3).await;

    let first = ApiKey::first_where(ApiKey::user_id.eq(user.id)).await?.expect("a key");
    app.delete(format!("/account/keys/{}", first.id))
        .acting_as(&user)
        .await
        .assert_redirect_to("/account");
    assert!(reload(&first).await?.revoked_at.is_some());
    api_key::issue(&user, None).await?;
    app.assert_database_count("api_keys", 4).await;
    Ok(())
}

/// Revoked keys stay, so the page lists the newest 20 of them, after every active key.
#[laravel::test]
async fn the_key_list_is_bounded_and_keeps_the_active_keys(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (_, active) = api_key::issue(&user, None).await?;
    for _ in 0..25 {
        let (_, key) = api_key::issue(&user, None).await?;
        api_key::revoke(user.id, key.id).await?;
    }

    app.get("/account")
        .acting_as(&user)
        .await
        .assert_inertia()
        .has_count("keys", 21)
        .equals("keys.0.id", active.id)
        .equals("keys.0.revoked", false);
    Ok(())
}

/// A leaked key can be revoked at once, however many keys were made in the hour.
#[laravel::test]
async fn making_keys_does_not_hold_back_revoking(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    for _ in 0..20 {
        app.post("/account/keys").acting_as(&user).await.assert_redirect();
    }
    app.post("/account/keys")
        .acting_as(&user)
        .await
        .assert_too_many_requests();

    let key = ApiKey::first_where(ApiKey::user_id.eq(user.id)).await?.expect("a key");
    app.delete(format!("/account/keys/{}", key.id))
        .acting_as(&user)
        .await
        .assert_redirect_to("/account");
    assert!(reload(&key).await?.revoked_at.is_some());
    Ok(())
}

#[laravel::test(app = with_feedback)]
async fn a_revoked_key_answers_401_with_a_bearer_challenge(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let user = User::factory().create().await?;
    let (plaintext, key) = api_key::issue(&user, None).await?;
    assert!(api_key::revoke(user.id, key.id).await?);

    for (route, response) in call_each(&app, &plaintext).await {
        response.assert_unauthorized();
        assert_eq!(response.header("www-authenticate"), Some("Bearer"), "{route}");
        assert_eq!(response.json()["error"], "unauthorized", "{route}");
    }
    Ok(())
}

#[laravel::test(app = with_feedback)]
async fn an_unknown_ctx9sk_key_answers_401(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    for token in [
        format!("ctx9sk-{}", laravel::str::random(43)),
        "ctx9sk-short".to_owned(),
    ] {
        for (route, response) in call_each(&app, &token).await {
            response.assert_unauthorized();
            assert_eq!(response.header("www-authenticate"), Some("Bearer"), "{route} {token}");
        }
    }
    Ok(())
}

#[laravel::test(app = with_feedback)]
async fn a_bearer_without_the_prefix_is_anonymous(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;

    for (route, response) in call_each(&app, "ctx7sk-the-upstream-clients-own-key").await {
        assert_eq!(response.status(), 200, "{route}: {}", response.text());
    }
    Ok(())
}

#[laravel::test(app = with_feedback)]
async fn keys_work_on_mcp_and_api(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    let user = User::factory().create().await?;
    let (plaintext, mut key) = api_key::issue(&user, None).await?;

    for route in ROUTES {
        let response = call(&app, route, &plaintext).await;
        assert_eq!(response.status(), 200, "{route}: {}", response.text());
        key = reload(&key).await?;
        assert!(key.last_used_at.is_some(), "{route} authenticated with the key");
        update!(key {
            last_used_at: None::<laravel::time::Timestamp>
        })
        .await?;
    }

    app.get("/api/v2/caller")
        .token(&plaintext)
        .await
        .assert_ok()
        .assert_see(&format!("Some({}) Some(KeyId({}))", user.id, key.id));
    app.get("/api/v2/caller").await.assert_ok().assert_see("None None");
    Ok(())
}

#[laravel::test]
async fn guests_are_sent_to_sign_in(app: Application) {
    app.get("/account").await.assert_redirect_to("/auth/github/redirect");
}

#[laravel::test]
async fn last_used_at_is_written_at_most_hourly(app: Application) -> laravel::Result<()> {
    let user = User::factory().create().await?;
    let (plaintext, key) = api_key::issue(&user, None).await?;
    let call = || app.post("/mcp").token(&plaintext).json(mcp_list());

    call().await.assert_ok();
    let first = reload(&key).await?.last_used_at.expect("written on first use");

    app.travel(59.minutes());
    call().await.assert_ok();
    assert_eq!(
        reload(&key).await?.last_used_at,
        Some(first),
        "not again within the hour"
    );

    app.travel(2.minutes());
    call().await.assert_ok();
    let later = reload(&key).await?.last_used_at.expect("still set");
    assert!(later > first, "written again after an hour");
    Ok(())
}

#[laravel::test]
async fn a_young_github_account_cannot_make_a_key(app: Application) -> laravel::Result<()> {
    let young = create!(User::factory() { github_created_at: laravel::now().minus(5.days()) }).await?;
    let unknown_age = create!(User::factory() {
        github_created_at: None::<laravel::time::Timestamp>,
    })
    .await?;

    for user in [&young, &unknown_age] {
        let refused = api_key::issue(user, None).await.expect_err("too young");
        assert!(
            matches!(refused.downcast_ref::<KeyError>(), Some(KeyError::AccountTooYoung)),
            "{refused}"
        );
        app.post("/account/keys")
            .acting_as(user)
            .from("/account")
            .await
            .assert_redirect_back_with_errors(&["key"]);
    }
    app.assert_database_empty("api_keys").await;

    let may_make_keys_at = young.github_created_at.expect("an age").plus(30.days());
    app.get("/account")
        .acting_as(&young)
        .await
        .assert_inertia()
        .equals("canMakeKeys", false)
        .equals("mayMakeKeysAt", may_make_keys_at);
    app.get("/account")
        .acting_as(&unknown_age)
        .await
        .assert_inertia()
        .equals("canMakeKeys", false)
        .equals("mayMakeKeysAt", Value::Null);
    Ok(())
}

#[laravel::test(app = with_feedback)]
async fn no_key_text_in_logs_or_errors(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let user = User::factory().create().await?;
    let (live, _) = api_key::issue(&user, None).await?;
    let (revoked, key) = api_key::issue(&user, None).await?;
    api_key::revoke(user.id, key.id).await?;
    let unknown = format!("ctx9sk-{}", laravel::str::random(43));

    let logs = Logs::default();
    let answers = {
        let _capture = tracing::subscriber::set_default(logs.clone());
        // The capture is only this thread's subscriber, so a callsite another test's thread
        // reaches first is cached as off. After one pass every callsite on the path is known,
        // and the rebuild turns them on for the pass that counts.
        refused_and_failed(&app, [&revoked, &unknown], &live).await?;
        tracing::callsite::rebuild_interest_cache();
        logs.clear();
        refused_and_failed(&app, [&revoked, &unknown], &live).await?
    };

    let logged = logs.text();
    assert!(
        logged.contains("/api/v2/libs/search"),
        "the requests were logged: {logged}"
    );
    for token in [&live, &revoked, &unknown] {
        let hash = sha256_hex(token);
        assert!(!logged.contains(&hash), "a log line holds a key's hash: {logged}");
        assert!(!answers.contains(&hash), "a response holds a key's hash: {answers}");
        for window in 0..=token.len() - 8 {
            let text = &token[window..window + 8];
            assert!(!logged.contains(text), "a log line holds {text:?} of a key: {logged}");
            assert!(!answers.contains(text), "a response holds {text:?} of a key: {answers}");
        }
    }
    Ok(())
}

/// Calls each keyed route with each refused key, and a failing route with a live key, and returns
/// the answers' headers and bodies.
async fn refused_and_failed(app: &Application, refused: [&str; 2], live: &str) -> laravel::Result<String> {
    let mut answers = String::new();
    for token in refused {
        for (_, response) in call_each(app, token).await {
            response.assert_unauthorized();
            write!(answers, "{:?} {}", response.headers(), response.text())?;
        }
    }
    let debug_page = app.get("/api/v2/fails").token(live).header("accept", "text/html").await;
    debug_page
        .assert_internal_server_error()
        .assert_see("the handler failed");
    write!(answers, "{:?} {}", debug_page.headers(), debug_page.text())?;
    Ok(answers)
}

/// A refused key costs the caller's network its quota, so guessing keys is throttled.
#[laravel::test]
async fn a_refused_key_spends_the_callers_quota(app: Application) {
    // The count refills a call a second, so a slow run would otherwise get one back.
    app.freeze_time();
    let token = format!("ctx9sk-{}", laravel::str::random(43));
    for _ in 0..60 {
        app.post("/mcp")
            .token(&token)
            .json(mcp_list())
            .await
            .assert_unauthorized();
    }
    app.post("/mcp")
        .token(&token)
        .json(mcp_list())
        .await
        .assert_too_many_requests();
}

#[laravel::test]
async fn another_users_key_cannot_be_revoked(app: Application) -> laravel::Result<()> {
    let owner = User::factory().create().await?;
    let other = User::factory().create().await?;
    let (_, key) = api_key::issue(&owner, None).await?;

    app.delete(format!("/account/keys/{}", key.id))
        .acting_as(&other)
        .await
        .assert_not_found();
    assert!(!api_key::revoke(other.id, key.id).await?);
    assert!(reload(&key).await?.revoked_at.is_none());
    app.get("/account")
        .acting_as(&other)
        .await
        .assert_inertia()
        .has_count("keys", 0);
    Ok(())
}

/// Every span and event field logged on this thread while it is the default subscriber.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<String>>);

impl Logs {
    fn text(&self) -> String {
        self.0.lock().expect("the log buffer").clone()
    }

    fn clear(&self) {
        self.0.lock().expect("the log buffer").clear();
    }
}

impl Visit for Logs {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        let _ = writeln!(self.0.lock().expect("the log buffer"), "{}={value:?}", field.name());
    }
}

impl Subscriber for Logs {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        span.record(&mut self.clone());
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, values: &Record<'_>) {
        values.record(&mut self.clone());
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        event.record(&mut self.clone());
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
