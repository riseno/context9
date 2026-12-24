use app::http::middleware::client_network::client_network;
use app::models::{FoundVia, Library, LibraryOrigin, LibraryState, LibraryVersion, VersionState};
use app::ondemand::status::{self, Status};
use app::ondemand::{self, Lookup};
use app::workflows::IndexLibraryVersion;
use context9_core::LibraryId;
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::{context, task, workflow};
use serde_json::{Value, json};

/// An on-demand `/acme/widget` whose default version is in `state` at `generation`.
async fn widget(state: VersionState, generation: i32, error: Option<&str>) -> laravel::Result<Library> {
    let library = create!(Library::factory() {
        slug: "/acme/widget",
        title: "widget",
        origin: LibraryOrigin::OnDemand,
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state,
        generation,
        error: error.map(str::to_owned),
    })
    .await?;
    Ok(library)
}

#[laravel::test]
async fn ready_when_generation_is_positive(_app: Application) -> laravel::Result<()> {
    widget(VersionState::Finalized, 1, None).await?;
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}

#[laravel::test]
async fn a_failed_reindex_of_a_served_version_is_still_ready(_app: Application) -> laravel::Result<()> {
    widget(VersionState::Error, 2, Some("clone failed")).await?;
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::Ready));
    Ok(())
}

#[laravel::test]
async fn pending_for_queued_and_indexing_with_a_shrinking_eta(app: Application) -> laravel::Result<()> {
    let library = widget(VersionState::Queued, 0, None).await?;
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 90 })
    );

    app.travel(60.seconds());
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 30 })
    );

    let mut version = library.versions().first_or_fail().await?;
    laravel::model::update!(version {
        state: VersionState::Indexing
    })
    .await?;
    app.travel(10.minutes());
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { eta_seconds: 15 })
    );
    Ok(())
}

fn retry_in_an_hour() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_RETRY_MINUTES", "60")
        .create()
}

#[laravel::test(app = retry_in_an_hour)]
async fn failed_until_the_retry_delay_then_retry_due(app: Application) -> laravel::Result<()> {
    widget(VersionState::Error, 0, Some("no documentation files found")).await?;

    app.travel(59.minutes());
    let Some(Status::Failed {
        reason,
        retry_in_seconds,
    }) = status::status_of("/acme/widget").await?
    else {
        panic!("expected Failed");
    };
    assert_eq!(reason, "no documentation files found");
    assert!((1..=60).contains(&retry_in_seconds), "{retry_in_seconds}");

    app.travel(2.minutes());
    assert_eq!(status::status_of("/acme/widget").await?, Some(Status::RetryDue));
    Ok(())
}

#[laravel::test]
async fn rejected_for_disallowed(_app: Application) -> laravel::Result<()> {
    let library = widget(
        VersionState::Error,
        0,
        Some("licence none is not an OSI-approved licence we index"),
    )
    .await?;
    let mut library = library;
    laravel::model::update!(library {
        state: LibraryState::Disallowed
    })
    .await?;

    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Rejected {
            reason: "licence none is not an OSI-approved licence we index".to_owned()
        })
    );
    Ok(())
}

#[laravel::test]
async fn none_for_an_unknown_slug(_app: Application) -> laravel::Result<()> {
    assert_eq!(status::status_of("/acme/nothing").await?, None);
    Ok(())
}

#[test]
fn texts_are_single_line_and_never_empty() {
    assert_eq!(
        status::pending_text("/acme/widget", 90),
        "/acme/widget is being indexed. This is not an error. Ask again in about 90 seconds with the same library ID; until then there is no documentation to return."
    );
    assert_eq!(
        status::failed_text("/acme/widget", "no documentation files found", 3540),
        "Indexing /acme/widget failed: no documentation files found. It will be tried again in about 59 minutes. This is not an error in your request."
    );
    assert_eq!(
        status::failed_text("/acme/widget", "x", 30),
        "Indexing /acme/widget failed: x. It will be tried again in about 1 minute. This is not an error in your request."
    );
    assert_eq!(
        status::rejected_text("/acme/widget", "not allowed"),
        "/acme/widget cannot be indexed: not allowed."
    );
    assert_eq!(
        status::limited_text(30),
        "New libraries are being added at a limited rate. Try this lookup again in about 1 minute."
    );
    assert_eq!(
        status::limited_text(3540),
        "New libraries are being added at a limited rate. Try this lookup again in about 59 minutes."
    );

    let hostile = format!("first line\nsecond\r\n\tthird {}", "x".repeat(5000));
    let reason = status::reason(Some(&hostile));
    assert!(reason.chars().count() <= 200, "{}", reason.len());
    assert!(reason.starts_with("first line second third x"), "{reason}");
    for text in [
        status::failed_text("/acme/widget", &reason, 60),
        status::rejected_text("/acme/widget", &reason),
        status::pending_text("/acme/widget", 15),
    ] {
        assert!(
            !text.is_empty() && !text.contains(['\n', '\r', '*', '`', '#']),
            "{text}"
        );
    }
    assert_eq!(status::reason(None), "the indexer gave no reason");
    assert_eq!(status::reason(Some("  ")), "the indexer gave no reason");
    assert_eq!(status::reason(Some("library moved to /a/b.")), "library moved to /a/b");
}

fn on(envs: &[(&str, &str)]) -> Application {
    envs.iter()
        .fold(
            app::testing::configure().with_env("ONDEMAND_ENABLED", "true"),
            |app, (key, value)| app.with_env(*key, *value),
        )
        .create()
}

fn enabled() -> Application {
    on(&[])
}

fn mit() -> Value {
    json!({ "stargazers_count": 500, "archived": false, "license": { "spdx_id": "MIT" } })
}

/// npm knows `widget` as github.com/acme/widget, the GitHub API says MIT; nothing else is known.
fn registries(github: Value) -> HttpFake {
    client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", github)
        .with("api.github.com/search/*", json!({ "items": [] }))
        .with("*", 404)
}

fn pending(slug: &str) -> Lookup {
    Lookup::Pending {
        slug: slug.to_owned(),
        eta_seconds: 90,
    }
}

async fn on_demand_count() -> laravel::Result<u64> {
    Library::query()
        .filter(Library::origin.eq(LibraryOrigin::OnDemand))
        .count()
        .await
}

#[laravel::test(app = enabled)]
async fn an_unknown_name_registers_and_starts_one_run(_app: Application) -> laravel::Result<()> {
    let _http = registries(mit());
    let workflows = workflow::fake();

    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));

    let library = Library::first_where(Library::slug.eq("/acme/widget")).await?.unwrap();
    assert_eq!(
        (library.origin, library.repo_url.as_str()),
        (LibraryOrigin::OnDemand, "https://github.com/acme/widget")
    );
    let version = library.versions().first_or_fail().await?;
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == version.id);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn two_concurrent_misses_share_one_run(_app: Application) -> laravel::Result<()> {
    let _http = registries(mit());
    let workflows = workflow::fake();

    let (first, second) = task::join!(ondemand::request_by_name("widget"), ondemand::request_by_name("widget"));

    assert_eq!((first?, second?), (pending("/acme/widget"), pending("/acme/widget")));
    assert_eq!(on_demand_count().await?, 1);
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    Ok(())
}

fn one_per_ip() -> Application {
    on(&[("ONDEMAND_PER_IP_PER_HOUR", "1")])
}

#[laravel::test(app = one_per_ip)]
async fn a_second_call_costs_no_quota_or_lookup(_app: Application) -> laravel::Result<()> {
    let http = registries(mit());
    let _workflows = workflow::fake();
    ondemand::request_by_name("widget").await?;
    let sent = http.sent().len();

    for _ in 0..3 {
        let Lookup::Pending { slug, .. } = ondemand::request_by_name("widget").await? else {
            panic!("expected Pending");
        };
        assert_eq!(slug, "/acme/widget");
    }
    assert_eq!(http.sent().len(), sent, "no registry or GitHub request");
    assert!(
        matches!(ondemand::request_by_name("other").await?, Lookup::Throttled { .. }),
        "the one lookup was spent"
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_name_that_resolves_to_another_id_is_remembered(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "registry.npmjs.org/@acme%2Fwidget-js/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", mit())
        .with("*", 404);
    let _workflows = workflow::fake();
    assert_eq!(
        ondemand::request_by_name("@acme/widget-js").await?,
        pending("/acme/widget")
    );
    let sent = http.sent().len();

    assert!(matches!(
        ondemand::request_by_name("@acme/widget-js").await?,
        Lookup::Pending { .. }
    ));
    assert_eq!(http.sent().len(), sent);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn unknown_is_remembered(app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*", 404);

    assert_eq!(ondemand::request_by_name("nothing-here").await?, Lookup::Unknown);
    let sent = http.sent().len();
    assert!(sent > 0);
    assert_eq!(ondemand::request_by_name("Nothing-Here").await?, Lookup::Unknown);
    assert_eq!(http.sent().len(), sent, "the miss is cached");

    app.travel(61.minutes());
    assert_eq!(ondemand::request_by_name("nothing-here").await?, Lookup::Unknown);
    assert!(http.sent().len() > sent, "looked up again after the TTL");
    Ok(())
}

/// The re-review's R1: a GitHub API out of requests, or a registry that did not answer, says
/// nothing about the name. The lookup is to be tried again soon and nothing is remembered, so the
/// first one after the outage finds the library.
#[laravel::test(app = enabled)]
async fn an_upstream_failure_is_no_miss(_app: Application) -> laravel::Result<()> {
    let _workflows = workflow::fake();
    let npm = || {
        client::fake().with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
    };
    let outages = [
        npm().with("api.github.com/repos/*", 403),
        npm().with("api.github.com/*", client::failed_connection()),
        client::fake()
            .with("registry.npmjs.org/*", 503)
            .with("api.github.com/search/*", json!({ "items": [] })),
        client::fake().with("api.github.com/search/*", 403),
    ];
    for outage in outages {
        let _http = outage.with("*", 404);
        assert_eq!(ondemand::request_by_name("widget").await?, Lookup::Busy);
    }
    assert_eq!(on_demand_count().await?, 0);

    let _http = registries(mit());
    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));
    Ok(())
}

fn two_per_ip() -> Application {
    on(&[("ONDEMAND_PER_IP_PER_HOUR", "2")])
}

#[laravel::test(app = two_per_ip)]
async fn per_ip_limit(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    context::add_hidden("client_net", "203.0.113.7");
    assert_eq!(ondemand::request_by_name("first").await?, Lookup::Unknown);
    assert_eq!(ondemand::request_by_name("second").await?, Lookup::Unknown);
    let Lookup::Throttled { retry_after_seconds } = ondemand::request_by_name("third").await? else {
        panic!("expected Throttled");
    };
    assert!(retry_after_seconds > 0);

    context::add_hidden("client_net", "198.51.100.0/64");
    assert_eq!(
        ondemand::request_by_name("third").await?,
        Lookup::Unknown,
        "another network has its own quota"
    );
    Ok(())
}

fn two_in_all() -> Application {
    on(&[("ONDEMAND_GLOBAL_PER_HOUR", "2")])
}

#[laravel::test(app = two_in_all)]
async fn global_limit(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    for (network, name) in [("203.0.113.1", "first"), ("203.0.113.2", "second")] {
        context::add_hidden("client_net", network);
        assert_eq!(ondemand::request_by_name(name).await?, Lookup::Unknown);
    }
    context::add_hidden("client_net", "203.0.113.3");
    assert!(matches!(
        ondemand::request_by_name("third").await?,
        Lookup::Throttled { .. }
    ));
    Ok(())
}

fn one_an_hour_each_and_one_a_day() -> Application {
    on(&[("ONDEMAND_PER_IP_PER_HOUR", "1"), ("ONDEMAND_GLOBAL_PER_DAY", "1")])
}

/// A lookup the day's cap refuses spends nothing of its network's hour, so the network is told to
/// wait for the day, again and again, not for an hour it never used.
#[laravel::test(app = one_an_hour_each_and_one_a_day)]
async fn a_refused_lookup_spends_no_other_quota(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    context::add_hidden("client_net", "203.0.113.1");
    assert_eq!(ondemand::request_by_name("first").await?, Lookup::Unknown);

    context::add_hidden("client_net", "203.0.113.2");
    for name in ["second", "third"] {
        let Lookup::Throttled { retry_after_seconds } = ondemand::request_by_name(name).await? else {
            panic!("expected Throttled");
        };
        assert!(
            retry_after_seconds > 3600,
            "the day's cap, not the network's hour: {retry_after_seconds}"
        );
    }
    Ok(())
}

fn one_pending() -> Application {
    on(&[("ONDEMAND_MAX_PENDING", "1")])
}

#[laravel::test(app = one_pending)]
async fn pending_cap(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/gadget/*",
            json!({ "repository": "github:acme/gadget" }),
        )
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/*", mit())
        .with("*", 404);
    let _workflows = workflow::fake();
    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));

    assert_eq!(ondemand::request_by_name("gadget").await?, Lookup::Busy);
    assert_eq!(on_demand_count().await?, 1, "nothing more registered");
    Ok(())
}

/// The reviewer's M5 probe: a withdrawn library's other versions are left queued at generation
/// 0, and they never run.
fn three_pending() -> Application {
    on(&[("ONDEMAND_MAX_PENDING", "3")])
}

#[laravel::test(app = three_pending)]
async fn withdrawn_versions_leave_the_pending_cap(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/closed",
        origin: LibraryOrigin::OnDemand,
        state: LibraryState::Disallowed,
    })
    .await?;
    create!(LibraryVersion::factory() { library: &library, state: VersionState::Error }).await?;
    for label in ["v1", "v2", "v3"] {
        create!(LibraryVersion::factory() { library: &library, label, is_default: false, state: VersionState::Queued })
            .await?;
    }
    let _http = registries(mit());
    let _workflows = workflow::fake();
    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));
    Ok(())
}

/// The reviewer's M2 probe: a port in a registry's repository URL tied the GitHub ID
/// `/acme/widget` to a URL that never clones.
#[laravel::test(app = enabled)]
async fn a_repository_url_with_a_port_is_refused(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/evilpkg/*",
            json!({ "name": "evilpkg", "repository": "https://github.com:8443/acme/widget" }),
        )
        .with("api.github.com/repos/acme/widget", mit())
        .with("*", 404);
    let workflows = workflow::fake();
    assert_eq!(ondemand::request_by_name("evilpkg").await?, Lookup::Unknown);
    assert_eq!(on_demand_count().await?, 0);
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test(app = one_per_ip)]
async fn hostile_names_never_reach_the_network(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    let long = "a".repeat(5000);
    for name in [
        "react hooks",
        long.as_str(),
        "a\0b",
        "../x",
        "--upload-pack=x",
        "p\u{0456}no",
        "",
        "   ",
        "a:b",
    ] {
        assert_eq!(ondemand::request_by_name(name).await?, Lookup::Disabled, "{name:?}");
    }
    for id in [
        "/websites/x",
        "/github.com/o~n",
        "/llmstxt/x",
        "/a/--x",
        "/github.com/x",
    ] {
        assert_eq!(
            ondemand::request_by_id(&id.parse::<LibraryId>()?).await?,
            Lookup::Disabled,
            "{id}"
        );
    }
    http.assert_nothing_sent();
    let _http = client::fake().with("*", 404);
    assert_eq!(
        ondemand::request_by_name("real-name").await?,
        Lookup::Unknown,
        "no quota was used"
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn rejected_is_cached_and_never_registered(_app: Application) -> laravel::Result<()> {
    let http = registries(json!({ "stargazers_count": 500, "license": { "spdx_id": "BUSL-1.1" } }));
    let workflows = workflow::fake();

    let Lookup::Rejected { slug, reason } = ondemand::request_by_name("widget").await? else {
        panic!("expected Rejected");
    };
    assert_eq!(slug, "/acme/widget");
    assert!(reason.contains("licence"), "{reason}");
    assert_eq!(on_demand_count().await?, 0);
    let sent = http.sent().len();
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Rejected { .. }
    ));
    assert_eq!(http.sent().len(), sent);
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test(app = enabled)]
async fn archived_private_huge_and_proprietary_repositories_are_rejected(_app: Application) -> laravel::Result<()> {
    let _workflows = workflow::fake();
    let _http = client::fake()
        .with(
            "api.github.com/repos/acme/old",
            json!({ "stargazers_count": 500, "archived": true, "license": { "spdx_id": "MIT" } }),
        )
        .with(
            "api.github.com/repos/acme/busl",
            json!({ "stargazers_count": 500, "license": { "spdx_id": "BUSL-1.1" } }),
        )
        .with(
            "api.github.com/repos/acme/secret",
            json!({ "stargazers_count": 500, "private": true, "license": { "spdx_id": "MIT" } }),
        )
        .with(
            "api.github.com/repos/acme/huge",
            json!({ "stargazers_count": 500, "size": 6_000_000, "license": { "spdx_id": "MIT" } }),
        );
    for (id, says) in [
        ("/acme/old", "archived"),
        ("/acme/busl", "BUSL-1.1"),
        ("/acme/secret", "not public"),
        ("/acme/huge", "5 GB"),
    ] {
        let Lookup::Rejected { reason, .. } = ondemand::request_by_id(&id.parse()?).await? else {
            panic!("expected Rejected for {id}");
        };
        assert!(reason.contains(says), "{reason}");
    }
    assert_eq!(on_demand_count().await?, 0);
    Ok(())
}

/// The reviewer's H2 probe: GitHub's `size` is the whole history, and these clone at depth 1 in
/// 12 to 40 MB. The clone's own cap bounds them; GitHub's `NOASSERTION` (numpy) or no licence
/// leaves the licence to the cloned file.
#[laravel::test(app = enabled)]
async fn large_histories_and_unclassified_licences_are_cloned_to_look(_app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    let meta = |stars: i64, size_kb: i64, license: Value| json!({ "stargazers_count": stars, "size": size_kb, "archived": false, "license": license });
    let bsd = json!({ "spdx_id": "BSD-3-Clause" });
    let repos = [
        ("/django/django", meta(84_000, 287_000, bsd.clone())),
        ("/rails/rails", meta(57_000, 304_000, json!({ "spdx_id": "MIT" }))),
        ("/pandas-dev/pandas", meta(46_000, 434_000, bsd)),
        ("/angular/angular", meta(97_000, 686_000, json!({ "spdx_id": "MIT" }))),
        (
            "/spring-projects/spring-boot",
            meta(77_000, 235_000, json!({ "spdx_id": "Apache-2.0" })),
        ),
        (
            "/numpy/numpy",
            meta(30_000, 120_000, json!({ "spdx_id": "NOASSERTION" })),
        ),
        ("/acme/plain", meta(500, 100, Value::Null)),
    ];
    let _http = repos.iter().fold(client::fake(), |fake, (slug, body)| {
        fake.with(&format!("api.github.com/repos{slug}"), body.clone())
    });
    for (slug, _) in &repos {
        assert_eq!(ondemand::request_by_id(&slug.parse()?).await?, pending(slug), "{slug}");
    }
    workflows.assert_started_times::<IndexLibraryVersion>(repos.len());
    Ok(())
}

/// The reviewer's H1 probe, on how a wrong answer stuck: a rejection was kept under the name for a
/// week, and a served library owned its name for good. A name's answer is checked again after
/// `ONDEMAND_NAME_TTL_HOURS`; a library ID's rejection stays for `ONDEMAND_REJECT_TTL_HOURS`.
#[laravel::test(app = enabled)]
async fn a_rejection_by_name_is_checked_again_after_a_day(app: Application) -> laravel::Result<()> {
    let http = registries(json!({ "stargazers_count": 500, "license": { "spdx_id": "BUSL-1.1" } }));
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Rejected { .. }
    ));
    let sent = http.sent().len();

    app.travel(23.hours());
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Rejected { .. }
    ));
    assert_eq!(http.sent().len(), sent, "remembered for the day");

    app.travel(2.hours());
    ondemand::request_by_name("widget").await?;
    assert!(http.sent().len() > sent, "asked again after it");
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_served_library_answers_its_name_until_the_name_is_checked_again(app: Application) -> laravel::Result<()> {
    let _workflows = workflow::fake();
    let _http = registries(mit());
    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));
    let mut version = Library::first_where(Library::slug.eq("/acme/widget"))
        .await?
        .unwrap()
        .versions()
        .first_or_fail()
        .await?;
    update!(version {
        state: VersionState::Finalized,
        generation: 1
    })
    .await?;

    let http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:real/widget" }),
        )
        .with("api.github.com/repos/real/widget", mit())
        .with("*", 404);
    app.travel(23.hours());
    assert_eq!(
        ondemand::request_by_name("widget").await?,
        Lookup::Ready("/acme/widget".to_owned())
    );
    http.assert_nothing_sent();

    app.travel(2.hours());
    assert_eq!(
        ondemand::request_by_name("widget").await?,
        pending("/real/widget"),
        "the name now resolves to another repository"
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_disallowed_library_does_not_keep_its_name(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/evil/widget",
        title: "widget",
        origin: LibraryOrigin::OnDemand,
        state: LibraryState::Disallowed,
    })
    .await?;
    create!(LibraryVersion::factory() { library: &library, state: VersionState::Error, error: "licence none is not an OSI-approved licence we index" }).await?;
    let _http = registries(mit());
    let _workflows = workflow::fake();

    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));
    assert!(
        matches!(
            ondemand::request_by_id(&"/evil/widget".parse()?).await?,
            Lookup::Rejected { .. }
        ),
        "its own ID still says why"
    );
    Ok(())
}

/// The reviewer's L3 probe: a failed run due for a retry restarted without spending quota or
/// checking the cap. A retry is a queued run like a new one.
fn one_per_ip_retry_in_an_hour() -> Application {
    on(&[("ONDEMAND_PER_IP_PER_HOUR", "1"), ("ONDEMAND_RETRY_MINUTES", "60")])
}

#[laravel::test(app = one_per_ip_retry_in_an_hour)]
async fn a_due_retry_spends_quota(app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*", 404);
    let workflows = workflow::fake();
    widget(VersionState::Error, 0, Some("clone failed")).await?;
    app.travel(61.minutes());
    assert_eq!(ondemand::request_by_name("spend-the-one").await?, Lookup::Unknown);

    assert!(matches!(
        ondemand::request_by_id(&"/acme/widget".parse()?).await?,
        Lookup::Throttled { .. }
    ));
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Throttled { .. }
    ));
    workflows.assert_nothing_started();
    Ok(())
}

fn one_pending_retry_in_an_hour() -> Application {
    on(&[("ONDEMAND_MAX_PENDING", "1"), ("ONDEMAND_RETRY_MINUTES", "60")])
}

#[laravel::test(app = one_pending_retry_in_an_hour)]
async fn a_due_retry_waits_for_room(app: Application) -> laravel::Result<()> {
    let workflows = workflow::fake();
    widget(VersionState::Error, 0, Some("clone failed")).await?;
    app.travel(61.minutes());
    let gadget =
        create!(Library::factory() { slug: "/acme/gadget", title: "gadget", origin: LibraryOrigin::OnDemand }).await?;
    create!(LibraryVersion::factory() { library: &gadget, state: VersionState::Queued }).await?;

    assert_eq!(ondemand::request_by_id(&"/acme/widget".parse()?).await?, Lookup::Busy);
    workflows.assert_nothing_started();
    Ok(())
}

/// Two misses at once both passed the cap check before either registered (the builder's minor).
#[laravel::test(app = one_pending)]
async fn concurrent_misses_never_pass_the_cap(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/gadget/*",
            json!({ "repository": "github:acme/gadget" }),
        )
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/*", mit())
        .with("*", 404);
    let _workflows = workflow::fake();

    let (widget, gadget) = task::join!(ondemand::request_by_name("widget"), ondemand::request_by_name("gadget"));

    let mut lookups = [widget?, gadget?];
    lookups.sort_by_key(|lookup| matches!(lookup, Lookup::Busy));
    assert!(matches!(lookups, [Lookup::Pending { .. }, Lookup::Busy]), "{lookups:?}");
    assert_eq!(on_demand_count().await?, 1);
    Ok(())
}

fn denying_acme() -> Application {
    on(&[("ONDEMAND_DENY", "/acme/*")])
}

#[laravel::test(app = denying_acme)]
async fn a_denied_library_is_rejected_without_a_licence_request(_app: Application) -> laravel::Result<()> {
    let http = registries(mit());
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Rejected { .. }
    ));
    let github = http
        .sent()
        .iter()
        .filter(|request| request.url().contains("api.github.com/repos"))
        .count();
    assert_eq!(github, 1, "only the stars the pick weighs");
    assert_eq!(on_demand_count().await?, 0);
    Ok(())
}

fn gitlab_only() -> Application {
    on(&[("ONDEMAND_HOSTS", "gitlab.com")])
}

#[laravel::test(app = gitlab_only)]
async fn a_repository_off_the_allowed_hosts_is_rejected(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "api.github.com/search/*",
            json!({ "items": [{ "name": "widget", "html_url": "https://github.com/acme/widget", "stargazers_count": 500 }] }),
        )
        .with("*", 404);
    let not_allowed = Lookup::Rejected {
        slug: "/acme/widget".to_owned(),
        reason: "it is not allowed on this server".to_owned(),
    };

    assert_eq!(ondemand::request_by_id(&"/acme/widget".parse()?).await?, not_allowed);
    assert_eq!(
        ondemand::request_by_name("widget").await?,
        not_allowed,
        "a GitHub search hit too"
    );
    http.assert_not_sent(|request| request.url().contains("api.github.com/repos"));
    assert_eq!(on_demand_count().await?, 0);
    Ok(())
}

#[laravel::test(app = enabled)]
async fn a_name_that_resolves_to_a_known_library_is_ready(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/pinojs/pino",
        title: "Pino logger",
        state: LibraryState::Active,
    })
    .await?;
    create!(LibraryVersion::factory() { library: &library, state: VersionState::Finalized, generation: 1 }).await?;
    let _http = client::fake()
        .with(
            "registry.npmjs.org/pino/*",
            json!({ "repository": "git+https://github.com/pinojs/pino.git" }),
        )
        .with("api.github.com/repos/pinojs/pino", mit())
        .with("*", 404);
    let workflows = workflow::fake();

    assert_eq!(
        ondemand::request_by_name("pino").await?,
        Lookup::Ready("/pinojs/pino".to_owned())
    );
    assert_eq!(Library::query().count().await?, 1);
    workflows.assert_nothing_started();
    Ok(())
}

fn retry_in_an_hour_enabled() -> Application {
    on(&[("ONDEMAND_RETRY_MINUTES", "60")])
}

#[laravel::test(app = retry_in_an_hour_enabled)]
async fn retry_after_a_failed_run(app: Application) -> laravel::Result<()> {
    widget(VersionState::Error, 0, Some("clone failed")).await?;
    let http = client::fake();
    let workflows = workflow::fake();

    let Lookup::Failed {
        slug,
        reason,
        retry_in_seconds,
    } = ondemand::request_by_name("widget").await?
    else {
        panic!("expected Failed");
    };
    assert_eq!((slug.as_str(), reason.as_str()), ("/acme/widget", "clone failed"));
    assert!(retry_in_seconds > 3000);
    workflows.assert_nothing_started();

    app.travel(61.minutes());
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    assert_eq!(on_demand_count().await?, 1, "the library row is reused");
    assert!(matches!(
        status::status_of("/acme/widget").await?,
        Some(Status::Pending { .. })
    ));
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = enabled)]
async fn request_by_id_maps_to_github(_app: Application) -> laravel::Result<()> {
    let http = registries(mit());
    let workflows = workflow::fake();

    assert_eq!(
        ondemand::request_by_id(&"/acme/widget/v2".parse()?).await?,
        pending("/acme/widget")
    );
    workflows.assert_started_times::<IndexLibraryVersion>(1);
    http.assert_not_sent(|request| request.url().contains("registry.npmjs.org"));

    let mut operator = create!(Library::factory() { slug: "/acme/closed" }).await?;
    update!(operator {
        state: LibraryState::Disallowed
    })
    .await?;
    assert_eq!(
        ondemand::request_by_id(&"/acme/closed".parse()?).await?,
        Lookup::Disabled
    );

    let mut rejected =
        create!(Library::factory() { slug: "/acme/proprietary", origin: LibraryOrigin::OnDemand }).await?;
    create!(LibraryVersion::factory() { library: &rejected, state: VersionState::Error, error: "licence none is not an OSI-approved licence we index" }).await?;
    update!(rejected {
        state: LibraryState::Disallowed
    })
    .await?;
    assert!(matches!(
        ondemand::request_by_id(&"/acme/proprietary".parse()?).await?,
        Lookup::Rejected { .. }
    ));
    Ok(())
}

/// The reviewer's H4 probe, first half: anyone could add any GitHub repository by its ID. An ID
/// needs the stars a search hit needs, and a GitHub API that does not answer adds nothing yet.
#[laravel::test(app = enabled)]
async fn an_id_needs_as_many_stars_as_a_search_hit(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "api.github.com/repos/acme/small",
            json!({ "stargazers_count": 99, "license": { "spdx_id": "MIT" } }),
        )
        .with("api.github.com/repos/acme/limited", 403)
        .with(
            "api.github.com/repos/acme/enough",
            json!({ "stargazers_count": 100, "license": { "spdx_id": "MIT" } }),
        );
    let workflows = workflow::fake();

    assert_eq!(
        ondemand::request_by_id(&"/acme/small".parse()?).await?,
        Lookup::Rejected {
            slug: "/acme/small".to_owned(),
            reason: "the repository has fewer than 100 stars".to_owned()
        }
    );
    assert_eq!(ondemand::request_by_id(&"/acme/limited".parse()?).await?, Lookup::Busy);
    assert_eq!(on_demand_count().await?, 0);
    workflows.assert_nothing_started();
    assert_eq!(
        ondemand::request_by_id(&"/acme/enough".parse()?).await?,
        pending("/acme/enough")
    );

    let _http = client::fake().with(
        "api.github.com/repos/acme/limited",
        json!({ "stargazers_count": 100, "license": { "spdx_id": "MIT" } }),
    );
    assert_eq!(
        ondemand::request_by_id(&"/acme/limited".parse()?).await?,
        pending("/acme/limited"),
        "the failure was not remembered"
    );
    Ok(())
}

fn trusting_riseno() -> Application {
    on(&[("ONDEMAND_TRUSTED_OWNERS", "riseno")])
}

/// An owner the operator trusts skips the star floor of a name and an ID, and nothing else: an
/// archived repository is still refused, another owner's still needs the stars, and the library
/// is no operator's, so its trust score stays its own.
#[laravel::test(app = trusting_riseno)]
async fn a_trusted_owner_skips_only_the_star_floor(_app: Application) -> laravel::Result<()> {
    let unstarred = json!({ "stargazers_count": 0, "license": { "spdx_id": "MIT" } });
    let _http = client::fake()
        .with(
            "crates.io/api/v1/crates/laravel-rota",
            json!({ "crate": { "repository": "https://github.com/riseno/laravel-rota" } }),
        )
        .with("api.github.com/repos/riseno/laravel-rota", unstarred.clone())
        .with("api.github.com/repos/riseno/laravel-shifts", unstarred.clone())
        .with(
            "api.github.com/repos/riseno/old",
            json!({ "stargazers_count": 0, "archived": true, "license": { "spdx_id": "MIT" } }),
        )
        .with("api.github.com/repos/acme/small", unstarred)
        .with("api.github.com/search/*", json!({ "items": [] }))
        .with("*", 404);
    let _workflows = workflow::fake();

    assert_eq!(
        ondemand::request_by_name("laravel-rota").await?,
        pending("/riseno/laravel-rota")
    );
    assert_eq!(
        ondemand::request_by_id(&"/riseno/laravel-shifts".parse()?).await?,
        pending("/riseno/laravel-shifts")
    );
    let Lookup::Rejected { reason, .. } = ondemand::request_by_id(&"/riseno/old".parse()?).await? else {
        panic!("an archived repository is refused");
    };
    assert!(reason.contains("archived"), "{reason}");
    assert!(matches!(
        ondemand::request_by_id(&"/acme/small".parse()?).await?,
        Lookup::Rejected { reason, .. } if reason.contains("100 stars")
    ));
    for (slug, found_via) in [
        ("/riseno/laravel-rota", FoundVia::Registry),
        ("/riseno/laravel-shifts", FoundVia::Id),
    ] {
        let library = Library::first_where(Library::slug.eq(slug)).await?.unwrap();
        assert_eq!(library.found_via, found_via, "{slug}");
    }
    Ok(())
}

/// The re-review's R2: with the GitHub API out of requests, a trusted owner's repository was taken
/// unchecked, so a free registry name or an ID could pin a name to a repository that does not
/// exist. Whether it exists, is archived or has a licence is checked first, or tried again later.
#[laravel::test(app = trusting_riseno)]
async fn a_trusted_owner_is_checked_like_any_other(_app: Application) -> laravel::Result<()> {
    let _workflows = workflow::fake();
    let registries = || {
        client::fake()
            .with(
                "crates.io/api/v1/crates/laravel-rota",
                json!({ "crate": { "repository": "https://github.com/riseno/laravel-rota" } }),
            )
            .with(
                "registry.npmjs.org/widget/*",
                json!({ "repository": "github:acme/widget" }),
            )
            .with(
                "pypi.org/pypi/widget/json",
                json!({ "info": { "project_urls": { "Source": "https://github.com/riseno/widget-fake" } } }),
            )
            .with("api.github.com/search/*", json!({ "items": [] }))
    };
    let _http = registries().with("api.github.com/repos/*", 403).with("*", 404);
    assert_eq!(ondemand::request_by_name("laravel-rota").await?, Lookup::Busy);
    assert_eq!(ondemand::request_by_name("widget").await?, Lookup::Busy);
    assert_eq!(
        ondemand::request_by_id(&"/riseno/made-up-1".parse()?).await?,
        Lookup::Busy
    );
    assert_eq!(on_demand_count().await?, 0);

    let _http = registries()
        .with(
            "api.github.com/repos/riseno/laravel-rota",
            json!({ "stargazers_count": 0, "license": { "spdx_id": "MIT" } }),
        )
        .with("api.github.com/repos/*", 404)
        .with("*", 404);
    assert_eq!(
        ondemand::request_by_name("laravel-rota").await?,
        pending("/riseno/laravel-rota")
    );
    assert_eq!(
        ondemand::request_by_id(&"/riseno/made-up-1".parse()?).await?,
        Lookup::Unknown
    );
    Ok(())
}

#[laravel::test(app = enabled)]
async fn an_id_github_does_not_have_is_unknown(_app: Application) -> laravel::Result<()> {
    let http = client::fake().with("api.github.com/repos/acme/ghost", 404);
    assert_eq!(ondemand::request_by_id(&"/acme/ghost".parse()?).await?, Lookup::Unknown);
    let sent = http.sent().len();
    assert_eq!(ondemand::request_by_id(&"/acme/ghost".parse()?).await?, Lookup::Unknown);
    assert_eq!(http.sent().len(), sent, "the miss is cached");
    assert_eq!(on_demand_count().await?, 0);
    Ok(())
}

#[laravel::test]
async fn disabled_by_default(_app: Application) -> laravel::Result<()> {
    let http = client::fake();
    assert_eq!(ondemand::request_by_name("widget").await?, Lookup::Disabled);
    assert_eq!(
        ondemand::request_by_id(&"/acme/widget".parse()?).await?,
        Lookup::Disabled
    );
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test]
async fn an_off_switch_mid_flight(_app: Application) -> laravel::Result<()> {
    widget(VersionState::Queued, 0, None).await?;
    let http = client::fake();
    let workflows = workflow::fake();

    assert_eq!(ondemand::request_by_name("widget").await?, pending("/acme/widget"));
    assert_eq!(
        ondemand::request_by_id(&"/acme/widget".parse()?).await?,
        pending("/acme/widget")
    );
    assert_eq!(ondemand::request_by_name("gadget").await?, Lookup::Disabled);
    http.assert_nothing_sent();
    workflows.assert_nothing_started();
    Ok(())
}

#[laravel::test]
async fn client_network_defaults_to_unknown(_app: Application) {
    assert_eq!(client_network(), "unknown");
    context::add_hidden("client_net", "203.0.113.7");
    assert_eq!(client_network(), "203.0.113.7");
}

#[laravel::test(app = enabled)]
async fn found_via_is_recorded(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "repository": "github:acme/widget" }),
        )
        .with("api.github.com/repos/*", mit())
        .with(
            "api.github.com/search/*",
            json!({ "items": [{ "name": "gizmo", "html_url": "https://github.com/acme/gizmo", "stargazers_count": 500 }] }),
        )
        .with("*", 404);
    let _workflows = workflow::fake();

    ondemand::request_by_name("widget").await?;
    ondemand::request_by_name("gizmo").await?;
    ondemand::request_by_id(&"/acme/sprocket".parse()?).await?;

    for (slug, found_via) in [
        ("/acme/widget", FoundVia::Registry),
        ("/acme/gizmo", FoundVia::Search),
        ("/acme/sprocket", FoundVia::Id),
    ] {
        let library = Library::first_where(Library::slug.eq(slug)).await?.expect(slug);
        assert_eq!(library.found_via, found_via, "{slug}");
    }
    Ok(())
}
