//! A rejection a lookup remembers ends with its cause: a change to the settings it was refused
//! under, or `ONDEMAND_REJECT_TTL_HOURS`.

use app::config::ondemand::OnDemand;
use app::models::{Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::ondemand::{self, Lookup, policy};
use app::retrieval::{self, Filter};
use context9_core::LibraryId;
use laravel::cache;
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

fn allow_a() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_ENABLED", "true")
        .with_env("ONDEMAND_ALLOW", "/a/*")
        .create()
}

/// Review ledger L4: a refusal was kept for a week whatever the operator changed meanwhile.
#[laravel::test(app = allow_a)]
async fn a_config_change_ends_a_remembered_rejection(_app: Application) -> laravel::Result<()> {
    let config = OnDemand::current();
    let Lookup::Rejected { reason, .. } = ondemand::request_by_id(&"/c/widget".parse()?).await? else {
        panic!("expected Rejected");
    };
    assert_eq!(reason, "it is not allowed on this server");
    let remembered = |config: &OnDemand| format!("ondemand:id:{}:/c/widget", policy::fingerprint(config));
    assert!(
        cache::has(&remembered(&config)).await?,
        "remembered under the settings that refused it"
    );

    for allow in [vec!["/b/*"], vec!["/a/*", "/c/*"]] {
        let changed = OnDemand {
            allow: allow.iter().map(|glob| (*glob).to_owned()).collect(),
            ..config.clone()
        };
        assert!(
            !cache::has(&remembered(&changed)).await?,
            "the next lookup under {allow:?} asks again"
        );
    }
    let fingerprint = policy::fingerprint(&config);
    for changed in [
        OnDemand {
            hosts: vec!["github.com".to_owned()],
            ..config.clone()
        },
        OnDemand {
            deny: vec!["/x/*".to_owned()],
            ..config.clone()
        },
        OnDemand {
            min_stars_search: 50,
            ..config.clone()
        },
        OnDemand {
            trusted_owners: vec!["acme".to_owned()],
            ..config.clone()
        },
    ] {
        assert_ne!(policy::fingerprint(&changed), fingerprint, "{changed:?}");
    }
    let unrelated = OnDemand {
        per_ip_per_hour: 1,
        github_token: "t".to_owned(),
        ..config.clone()
    };
    assert_eq!(policy::fingerprint(&unrelated), fingerprint);
    Ok(())
}

fn enabled() -> Application {
    app::testing::configure().with_env("ONDEMAND_ENABLED", "true").create()
}

#[laravel::test(app = enabled)]
async fn rejection_expires_after_24_hours(app: Application) -> laravel::Result<()> {
    let http = client::fake().with(
        "api.github.com/repos/acme/small",
        json!({ "stargazers_count": 3, "archived": false, "license": { "spdx_id": "MIT" } }),
    );
    let id: LibraryId = "/acme/small".parse()?;
    assert!(matches!(ondemand::request_by_id(&id).await?, Lookup::Rejected { .. }));
    let sent = http.sent().len();

    app.travel(23.hours());
    assert!(matches!(ondemand::request_by_id(&id).await?, Lookup::Rejected { .. }));
    assert_eq!(http.sent().len(), sent, "remembered for the day");

    app.travel(2.hours());
    ondemand::request_by_id(&id).await?;
    assert!(http.sent().len() > sent, "asked again after it");
    Ok(())
}

/// Review ledger L13: the library a name resolves to was read by a copy of the resolver's SELECT.
#[laravel::test(app = enabled)]
async fn served_result_and_resolve_share_one_select(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        title: "widget",
        origin: LibraryOrigin::OnDemand,
        state: LibraryState::Active,
        default_branch: "main",
        stars: 500,
        trust_score: 7.0,
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 2,
        total_tokens: 40,
        fallback: true,
        indexed_at: laravel::now(),
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        label: "v1",
        is_default: false,
        state: VersionState::Finalized,
        generation: 1,
    })
    .await?;
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with(
            "api.github.com/repos/acme/widget",
            json!({ "stargazers_count": 500, "archived": false, "license": { "spdx_id": "MIT" } }),
        )
        .with("*", 404);

    let listed = retrieval::resolve_libraries("widget", "", 10).await?;
    let selected = retrieval::select_libraries(Filter::Slug("/acme/widget")).await?;
    let (answered, lookup) = retrieval::resolve_with_on_demand("widget", "", 10).await?;

    assert_eq!(lookup, Lookup::Ready("/acme/widget".to_owned()));
    let [one] = selected.as_slice() else {
        panic!("one library selected: {}", selected.len());
    };
    assert_eq!(listed, std::slice::from_ref(&one.result));
    assert_eq!(answered, listed, "the served result is the one the resolver lists");
    assert_eq!(one.result.versions, ["v1"]);
    assert!(one.result.description.ends_with("(README and examples only)"));
    Ok(())
}
