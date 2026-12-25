use std::net::Ipv6Addr;

use app::config::limits::Limits;
use app::config::ondemand::OnDemand;
use app::http::handlers::RATE_LIMITED_TEXT;
use app::models::feedback::network_hash;
use app::models::{User, api_key};
use laravel::db;
use laravel::http::client;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use sha2::{Digest, Sha256};

const SEARCH: &str = "/api/v2/libs/search?libraryName=demo&query=routing";
const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";
const HOME: [u8; 4] = [203, 0, 113, 7];

fn initialize() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })
}

fn unknown_key() -> String {
    format!("ctx9sk-{}", laravel::str::random(43))
}

/// `count` keys, three to a user, as a user holds at most three.
async fn keys(count: usize) -> laravel::Result<Vec<String>> {
    let mut keys = Vec::new();
    while keys.len() < count {
        let user = User::factory().create().await?;
        for _ in 0..3.min(count - keys.len()) {
            keys.push(api_key::issue(&user, None).await?.0);
        }
    }
    Ok(keys)
}

/// The day's cap at 300, above the per-key and hourly counts these tests meet.
fn on_demand() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("ONDEMAND_GLOBAL_PER_DAY", "300")
        .create()
}

/// A search for a name nobody has looked up, which is one on-demand lookup.
async fn look_up(app: &Application, name: &str, key: Option<&str>) -> TestResponse {
    let request = app
        .get(format!("/api/v2/libs/search?libraryName={name}&query=routing"))
        .with_ip(HOME);
    match key {
        Some(key) => request.token(key).await,
        None => request.await,
    }
}

/// The status of each of `per_key` lookups by each key, key after key.
async fn statuses(app: &Application, keys: &[String], per_key: usize) -> Vec<u16> {
    let mut statuses = Vec::new();
    for (k, key) in keys.iter().enumerate() {
        for i in 0..per_key {
            statuses.push(look_up(app, &format!("lib-{k}-{i}"), Some(key)).await.status().as_u16());
        }
    }
    statuses
}

#[laravel::test]
async fn anonymous_and_keyed_limits_differ(app: Application) -> laravel::Result<()> {
    // The buckets refill steadily, so a slow run would otherwise get calls back.
    app.freeze_time();
    for _ in 0..60 {
        app.get(SEARCH)
            .with_ip(HOME)
            .await
            .assert_ok()
            .assert_header("x-ratelimit-limit", "60");
    }
    app.get(SEARCH).with_ip(HOME).await.assert_too_many_requests();

    let key = keys(1).await?.remove(0);
    for _ in 0..600 {
        app.get(SEARCH)
            .with_ip(HOME)
            .token(&key)
            .await
            .assert_ok()
            .assert_header("x-ratelimit-limit", "600");
    }
    app.get(SEARCH)
        .with_ip(HOME)
        .token(&key)
        .await
        .assert_too_many_requests();
    Ok(())
}

#[laravel::test]
async fn a_network_cannot_borrow_anothers_quota(app: Application) {
    app.freeze_time();
    for _ in 0..60 {
        app.get(SEARCH).with_ip(HOME).await.assert_ok();
    }
    app.get(SEARCH).with_ip(HOME).await.assert_too_many_requests();

    app.get(SEARCH)
        .with_ip([198, 51, 100, 7])
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "59");
}

#[laravel::test]
async fn keyed_calls_leave_the_networks_quota(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let key = keys(1).await?.remove(0);
    for _ in 0..100 {
        app.get(SEARCH).with_ip(HOME).token(&key).await.assert_ok();
    }

    for _ in 0..60 {
        app.get(SEARCH).with_ip(HOME).await.assert_ok();
    }
    app.get(SEARCH).with_ip(HOME).await.assert_too_many_requests();
    Ok(())
}

fn feedback_on() -> Application {
    app::testing::configure().with_env("FEEDBACK_ENABLED", "true").create()
}

/// Ratings of an unknown library are answered 404 after the count, so they spend it.
#[laravel::test(app = feedback_on)]
async fn feedback_counts_in_its_own_bucket(app: Application) {
    app.freeze_time();
    let rate = || {
        app.post("/api/v2/feedback")
            .with_ip(HOME)
            .json(json!({ "libraryId": "/acme/unknown", "score": 4, "comment": "Covers routing." }))
    };
    for _ in 0..60 {
        app.get(SEARCH).with_ip(HOME).await.assert_ok();
    }

    for remaining in (0..60).rev() {
        rate()
            .await
            .assert_not_found()
            .assert_header("x-ratelimit-remaining", &remaining.to_string());
    }
    rate().await.assert_too_many_requests();
}

/// Each route counts in its own bucket.
#[laravel::test]
async fn one_route_spent_leaves_the_others(app: Application) {
    app.freeze_time();
    for _ in 0..60 {
        app.get(SEARCH).await.assert_ok();
    }
    app.get(SEARCH).await.assert_too_many_requests();

    app.get(CONTEXT)
        .await
        .assert_not_found()
        .assert_header("x-ratelimit-remaining", "59");
    app.post("/mcp")
        .json(initialize())
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "59");
}

#[laravel::test]
async fn a_v6_48_is_one_caller(app: Application) {
    app.freeze_time();
    let in_one_48 = [
        Ipv6Addr::new(0x2001, 0xdb8, 1, 0, 0, 0, 0, 1),
        Ipv6Addr::new(0x2001, 0xdb8, 1, 0xffff, 0, 0, 0, 1),
    ];

    for ip in in_one_48.iter().cycle().take(60) {
        app.get(SEARCH).with_ip(*ip).await.assert_ok();
    }
    for ip in in_one_48 {
        app.get(SEARCH).with_ip(ip).await.assert_too_many_requests();
    }
    app.get(SEARCH)
        .with_ip(Ipv6Addr::new(0x2001, 0xdb8, 2, 0, 0, 0, 0, 1))
        .await
        .assert_ok();
}

#[laravel::test]
async fn a_429_carries_retry_after_and_the_existing_json_shape(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    for _ in 0..60 {
        app.get(SEARCH).await.assert_ok();
        app.post("/mcp").json(initialize()).await.assert_ok();
    }
    let fixture: Value = serde_json::from_str(&std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/contract/error_429.json"
    ))?)?;

    let fields = |value: &Value| {
        value
            .as_object()
            .map(|object| object.keys().cloned().collect::<Vec<_>>())
    };
    // A refused key spends the network's quota, so it is answered as an anonymous call is.
    for response in [app.get(SEARCH).await, app.get(SEARCH).token(unknown_key()).await] {
        response.assert_too_many_requests().assert_header_present("retry-after");
        let body = response.json();
        assert_eq!(fields(&body), fields(&fixture));
        assert_eq!(body["error"], "rate_limited");
        assert_eq!(body["message"], RATE_LIMITED_TEXT);
    }

    let mcp = app.post("/mcp").json(initialize()).await;
    mcp.assert_too_many_requests().assert_header_present("retry-after");
    assert_eq!(mcp.json()["error"]["code"], -32004);
    assert_eq!(mcp.json()["error"]["message"], RATE_LIMITED_TEXT);
    Ok(())
}

/// 31 keys each spend 10 lookups: the 61st lookup in the hour is throttled.
#[laravel::test(app = on_demand)]
async fn many_keys_do_not_lift_the_global_ondemand_cap(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    app.freeze_time();
    let keys = keys(31).await?;

    let statuses = statuses(&app, &keys, 10).await;

    assert_eq!(statuses[..60], [200; 60]);
    assert_eq!(statuses[60..], [429; 250]);
    Ok(())
}

fn on_demand_without_the_hourly_cap() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("ONDEMAND_GLOBAL_PER_HOUR", "1000")
        .with_env("ONDEMAND_GLOBAL_PER_DAY", "300")
        .create()
}

/// With the hourly cap out of the way, 31 keys each spending 10 lookups meet the day's: the 301st
/// is throttled, and an hour later only the hour's share of the day's 300 is back.
#[laravel::test(app = on_demand_without_the_hourly_cap)]
async fn many_keys_do_not_lift_the_daily_ondemand_cap(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    app.freeze_time();
    let keys = keys(31).await?;

    let statuses = statuses(&app, &keys, 10).await;
    assert_eq!(statuses[..300], [200; 300]);
    assert_eq!(statuses[300..], [429; 10]);

    app.travel(1.hour());
    let mut later = Vec::new();
    for i in 0..13 {
        let response = look_up(&app, &format!("later-{i}"), Some(&keys[0])).await;
        later.push(response.status().as_u16());
    }
    assert_eq!(later[..12], [200; 12], "300 a day is 12.5 an hour");
    assert_eq!(later[12], 429);
    Ok(())
}

#[laravel::test(app = on_demand)]
async fn a_key_spends_its_own_ondemand_quota_not_its_networks(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    app.freeze_time();
    let key = keys(1).await?.remove(0);

    for i in 0..30 {
        look_up(&app, &format!("keyed-{i}"), Some(&key)).await.assert_ok();
    }
    look_up(&app, "keyed-30", Some(&key)).await.assert_too_many_requests();

    for i in 0..10 {
        look_up(&app, &format!("anonymous-{i}"), None).await.assert_ok();
    }
    look_up(&app, "anonymous-10", None).await.assert_too_many_requests();
    Ok(())
}

/// The launch defaults: what a hostile day of lookups can register.
#[laravel::test]
async fn on_demand_is_narrow_by_default(_app: Application) {
    let limits = Limits::current();
    assert_eq!((limits.ondemand_daily_global, limits.ondemand_library_cap), (30, 100));
}

fn on_the_database_store() -> Application {
    app::testing::configure().with_env("CACHE_STORE", "database").create()
}

/// Where the framework's rate limiter keeps `key`'s count: an unkeyed hash, which for an IPv4
/// address alone a database copy could search.
fn bucket(key: &str) -> String {
    format!("rate_limit:{}", hex::encode(&Sha256::digest(key)[..16]))
}

#[laravel::test(app = on_the_database_store)]
async fn rate_limit_buckets_are_keyed_with_a_secret(app: Application) -> laravel::Result<()> {
    app.get(SEARCH).with_ip(HOME).await.assert_ok();
    app.get("/about").with_ip(HOME).await.assert_ok();
    app.get("/auth/github/redirect").with_ip(HOME).await;

    let kept = db::query!("SELECT key FROM cache").select_as::<String>().await?;
    let held = |key: String| kept.iter().any(|stored| stored.ends_with(&bucket(&key)));
    let hashed = network_hash("203.0.113.7");
    assert!(held(format!("api:search|net:{hashed}")), "{kept:?}");
    assert!(!held("api:search|net:203.0.113.7".to_owned()));
    assert!(kept.iter().filter(|key| key.contains("rate_limit:")).count() >= 3);
    for plain in ["pages|net:203.0.113.7", "auth|net:203.0.113.7"] {
        assert!(!held(plain.to_owned()), "{plain}");
    }
    Ok(())
}

#[laravel::test]
async fn unauthenticated_mcp_initialize_is_not_throttled_below_the_limit(app: Application) {
    app.freeze_time();
    for remaining in (0..60).rev() {
        app.post("/mcp")
            .json(initialize())
            .await
            .assert_ok()
            .assert_header("x-ratelimit-limit", "60")
            .assert_header("x-ratelimit-remaining", &remaining.to_string());
    }
}

#[laravel::test]
async fn limits_are_documented(_app: Application) -> laravel::Result<()> {
    let contract = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/CONTRACT.md"))?;
    let section = contract
        .split("\n## Limits\n")
        .nth(1)
        .and_then(|rest| rest.split("\n## ").next())
        .expect("a Limits section");
    let (limits, on_demand) = (Limits::current(), OnDemand::current());

    for (setting, default) in [
        ("LIMIT_ANON_PER_MINUTE", u64::from(limits.anon_per_minute)),
        ("LIMIT_KEY_PER_MINUTE", u64::from(limits.key_per_minute)),
        ("ONDEMAND_PER_IP_PER_HOUR", on_demand.per_ip_per_hour),
        ("ONDEMAND_PER_KEY_PER_HOUR", u64::from(limits.ondemand_key_per_hour)),
        ("ONDEMAND_GLOBAL_PER_HOUR", on_demand.global_per_hour),
        ("ONDEMAND_GLOBAL_PER_DAY", u64::from(limits.ondemand_daily_global)),
        ("LIMIT_SUBMISSIONS_PER_DAY", u64::from(limits.submissions_per_day)),
        ("LIMIT_REPORTS_PER_DAY", u64::from(limits.reports_per_day)),
    ] {
        let row = format!("| `{setting}` | `{default}` |");
        assert!(section.contains(&row), "no {row} in CONTRACT.md's Limits");
    }
    for header in ["X-RateLimit-Limit: 60\n", "X-RateLimit-Limit: 600\n"] {
        assert!(section.contains(header), "no example with {header:?}");
    }
    Ok(())
}
