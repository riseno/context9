mod support;

use app::catalogue::counters;
use app::console;
use app::ingest::register;
use app::models::{Candidate, CandidateStatus, FeedCursor, LibraryKind, LibraryState, Takedown};
use app::seed::discover::{self, Report};
use app::workflows::IndexLibraryVersion;
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};
use support::git::Repo;
use support::github_library;

fn discovering() -> Application {
    app::testing::configure()
        .with_envs([("CATALOGUE_DISCOVER", "true"), ("GITHUB_TOKEN", "t")])
        .create()
}

/// What GitHub says of `owner/name`; the name decides.
fn repository(owner: &str, name: &str) -> Value {
    let full_name = match name {
        "moved" => "acme/newname".to_owned(),
        "relocated" => "acme/elsewhere".to_owned(),
        _ => format!("{owner}/{name}"),
    };
    let topics = match name {
        "lessons" => json!([{ "topic": { "name": "tutorial" } }]),
        _ => json!([]),
    };
    let root = match name {
        "nodocs" | "bigreadme" => json!([{ "name": "README.md", "type": "blob" }, { "name": "src", "type": "tree" }]),
        _ => json!([{ "name": "Docs", "type": "tree" }]),
    };
    json!({
        "nameWithOwner": full_name,
        "stargazerCount": if name == "obscure" { 99 } else { 100 },
        "isArchived": name == "archived",
        "isFork": name == "forked",
        "isPrivate": false,
        "isDisabled": false,
        "description": if name == "linklist" { "A curated list of things" } else { "A library" },
        "licenseInfo": { "spdxId": if name == "closed" { "NOASSERTION" } else { "MIT" } },
        "repositoryTopics": { "nodes": topics },
        "root": { "entries": root },
    })
}

/// The quoted text after each `key` in `query`.
fn quoted<'a>(query: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    query.split(key).skip(1).filter_map(|rest| rest.split('"').next())
}

fn answer(request: &Request) -> Value {
    let query = request.data()["query"].as_str().expect("a query").to_owned();
    let mut data = serde_json::Map::new();
    let mut errors = Vec::new();
    for part in query.split("repository(owner: ").skip(1).enumerate() {
        let (index, part) = part;
        let alias = format!("r{index}");
        let owner = part.split('"').nth(1).expect("an owner");
        let name = quoted(part, "name: \"").next().expect("a name");
        if part.contains("byteSize") {
            let size = if name == "bigreadme" { 1500 } else { 1499 };
            data.insert(alias, json!({ "m0": { "byteSize": size } }));
        } else if name == "vanished" {
            errors.push(json!({ "type": "NOT_FOUND", "path": [alias], "message": "gone" }));
            data.insert(alias, Value::Null);
        } else {
            data.insert(alias, repository(owner, name));
        }
    }
    json!({ "data": data, "errors": errors })
}

/// GitHub, and ecosyste.ms answering as `pages` does. One fake: a second would replace it.
fn faked(pages: impl Fn(&Request) -> String + Send + Sync + 'static) -> HttpFake {
    paged(move |request| client::response().body(pages(request)))
}

/// [`faked`], for pages that may fail.
fn paged(pages: impl Fn(&Request) -> client::FakeResponse + Send + Sync + 'static) -> HttpFake {
    client::fake()
        .with("packages.ecosyste.ms/*", move |request: &Request| pages(request))
        .with("api.github.com/graphql", |request: &Request| answer(request))
}

/// A ranking page of packages `(package, repository)`.
fn packages(rows: &[(&str, &str)]) -> String {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(name, repo)| json!({ "name": name, "repository_url": format!("https://github.com/{repo}") }))
        .collect();
    Value::from(rows).to_string()
}

/// A page of 100 packages, all of `acme/widget`, which says there is a next one.
fn full_page() -> String {
    let names: Vec<String> = (0..100).map(|n| format!("p{n}")).collect();
    let rows: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "acme/widget")).collect();
    packages(&rows)
}

/// npm ranks `acme/<name>` for each name, in that order, under the package `name`.
fn ranking(names: &[&str]) -> HttpFake {
    let rows: Vec<(String, String)> = names
        .iter()
        .map(|name| ((*name).to_owned(), format!("acme/{name}")))
        .collect();
    let rows: Vec<(&str, &str)> = rows.iter().map(|(name, repo)| (name.as_str(), repo.as_str())).collect();
    let body = packages(&rows);
    faked(
        move |request: &Request| match request.url().contains("/registries/npmjs.org/") {
            true => body.clone(),
            false => "[]".to_owned(),
        },
    )
}

async fn candidate(repo: &str) -> laravel::Result<Candidate> {
    Candidate::query()
        .filter(Candidate::repo.eq(repo))
        .first_or_fail()
        .await
}

fn skipped(report: &Report) -> Vec<(&str, &str)> {
    report
        .skipped
        .iter()
        .map(|(repo, reason)| (repo.as_str(), reason.as_str()))
        .collect()
}

#[laravel::test(app = discovering)]
async fn new_popular_repository_becomes_a_candidate(_app: Application) -> laravel::Result<()> {
    let _http = ranking(&["widget", "bigreadme"]);

    let report = discover::discover(false).await?;

    assert_eq!(report.added, ["acme/widget", "acme/bigreadme"]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let found = candidate("acme/widget").await?;
    assert_eq!(found.status, CandidateStatus::Found);
    assert_eq!((found.license.as_str(), found.stars, found.sort_key), ("MIT", 100, 1.0));
    assert_eq!(
        found.registries,
        json!([{ "registry": "npm", "name": "widget", "rank": 1 }])
    );
    assert_eq!(candidate("acme/bigreadme").await?.sort_key, 2.0);
    let stored = FeedCursor::query()
        .filter(FeedCursor::feed.eq("report:discover"))
        .first_or_fail()
        .await?;
    let stored: Report = serde_json::from_str(&stored.cursor.unwrap_or_default())?;
    assert_eq!(stored.added, report.added);
    assert!(
        !FeedCursor::query()
            .filter(FeedCursor::feed.eq("discover:npm"))
            .exists()
            .await?,
        "the next run reads the rankings again"
    );
    Ok(())
}

#[laravel::test(app = discovering)]
async fn existing_library_is_not_a_candidate(_app: Application) -> laravel::Result<()> {
    github_library("/acme/widget", LibraryState::Active).await?;
    let http = ranking(&["widget"]);

    let report = discover::discover(false).await?;

    assert!(report.added.is_empty() && report.skipped.is_empty(), "{report:?}");
    assert_eq!(Candidate::query().count().await?, 0);
    http.assert_not_sent(|request| {
        request.data()["query"]
            .as_str()
            .is_some_and(|q| q.contains("stargazerCount"))
    });
    Ok(())
}

#[laravel::test(app = discovering)]
async fn skip_reasons_are_reported(_app: Application) -> laravel::Result<()> {
    github_library("/acme/newname", LibraryState::Active).await?;
    create!(Takedown {
        slug: "/acme/takendown",
        repo_url: "https://github.com/acme/takendown",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
        created_at: laravel::now().timestamp(),
    })
    .await?;
    let _pages = ranking(&[
        "archived",
        "forked",
        "obscure",
        "closed",
        "takendown",
        "moved",
        "vanished",
        "lessons",
        "linklist",
        "awesome-things",
        "nodocs",
        "relocated",
    ]);

    let report = discover::discover(false).await?;

    assert_eq!(
        skipped(&report),
        [
            ("acme/archived", "archived or private"),
            ("acme/forked", "a fork"),
            ("acme/obscure", "too few stars"),
            ("acme/closed", "licence not indexed"),
            ("acme/takendown", "removed at the owner's request"),
            ("acme/moved", "already registered as /acme/newname"),
            ("acme/vanished", "repository not found"),
            ("acme/lessons", "not a library"),
            ("acme/linklist", "not a library"),
            ("acme/awesome-things", "not a library"),
            ("acme/nodocs", "no docs"),
            ("acme/relocated", "renamed to acme/elsewhere"),
        ]
    );
    assert_eq!(report.added, ["acme/elsewhere"]);
    let row = candidate("acme/forked").await?;
    assert_eq!(row.status, CandidateStatus::Skipped);
    assert_eq!(row.reason.as_deref(), Some("a fork"));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_takedown_under_the_old_name_follows_the_rename(_app: Application) -> laravel::Result<()> {
    create!(Takedown {
        slug: "/acme/relocated",
        repo_url: "https://github.com/acme/relocated",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
        created_at: laravel::now().timestamp(),
    })
    .await?;
    let _http = ranking(&["relocated"]);

    let report = discover::discover(false).await?;

    assert!(report.added.is_empty(), "{report:?}");
    assert_eq!(
        candidate("acme/elsewhere").await?.reason.as_deref(),
        Some("removed at the owner's request")
    );
    Ok(())
}

#[laravel::test(app = discovering)]
async fn excluded_packages_and_repositories_take_no_place(_app: Application) -> laravel::Result<()> {
    let _http = faked(|request: &Request| {
        match request.url().contains("/registries/npmjs.org/") {
            // `commander` is a row of seed/EXCLUDED.md.
            true => packages(&[
                ("commander", "tj/commander.js"),
                ("types", "definitelytyped/definitelytyped"),
                ("widget", "acme/widget"),
            ]),
            false => "[]".to_owned(),
        }
    });

    let report = discover::discover(false).await?;

    assert_eq!(report.added, ["acme/widget"]);
    assert_eq!(skipped(&report), [("definitelytyped/definitelytyped", "not a library")]);
    assert_eq!(candidate("acme/widget").await?.sort_key, 2.0, "commander held no place");
    Ok(())
}

#[laravel::test(app = discovering)]
async fn rejected_candidate_is_not_asked_again_before_retry_after(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let http = ranking(&["forked"]);
    discover::discover(false).await?;
    // 12 ranking pages and one query.
    http.assert_sent_count(13);

    app.travel(29.days());
    let again = discover::discover(false).await?;

    assert!(again.skipped.is_empty(), "{again:?}");
    app.travel(2.days());
    let after = discover::discover(false).await?;
    assert_eq!(skipped(&after), [("acme/forked", "a fork")]);
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_later_run_moves_a_found_candidate_to_its_new_place(_app: Application) -> laravel::Result<()> {
    {
        let _pages = ranking(&["widget"]);
        discover::discover(false).await?;
    }
    let _pages = ranking(&["other", "widget"]);

    let report = discover::discover(false).await?;

    assert_eq!(report.added, ["acme/other"]);
    assert_eq!(candidate("acme/widget").await?.sort_key, 2.0);
    Ok(())
}

/// [`discovering`], to two pages: each page read waits a second.
fn shallow() -> Application {
    app::testing::configure()
        .with_envs([
            ("CATALOGUE_DISCOVER", "true"),
            ("CATALOGUE_DEPTH_PAGES", "2"),
            ("GITHUB_TOKEN", "t"),
        ])
        .create()
}

/// npm's second page fails; every other page is `body`.
fn failing_second_page(body: String) -> HttpFake {
    paged(
        move |request: &Request| match request.url().contains("npmjs.org") && request.url().ends_with("&page=2") {
            true => client::response().status(503),
            false => client::response().body(body.clone()),
        },
    )
}

fn first_npm_page(request: &Request) -> bool {
    request.url().contains("npmjs.org")
        && request.url().contains("dependent_packages_count")
        && request.url().ends_with("&page=1")
}

#[laravel::test(app = shallow)]
async fn a_failed_page_keeps_the_rows_read_and_the_other_registries(_app: Application) -> laravel::Result<()> {
    let http = failing_second_page(full_page());

    let report = discover::discover(false).await?;

    assert_eq!(report.added, ["acme/widget"]);
    assert!(report.short_rankings.contains(&"npm".to_owned()), "{report:?}");
    http.assert_sent(|request| request.url().contains("rubygems.org"));
    Ok(())
}

#[laravel::test(app = shallow)]
async fn a_failed_ranking_resumes_at_the_stored_page(_app: Application) -> laravel::Result<()> {
    {
        let _failing = failing_second_page(full_page());
        discover::discover(false).await?;
    }
    let http = faked(|_: &Request| "[]".to_owned());

    discover::discover(false).await?;

    http.assert_not_sent(first_npm_page);
    Ok(())
}

#[laravel::test(app = shallow)]
async fn a_ranking_that_keeps_failing_does_not_refetch_the_finished_ones(_app: Application) -> laravel::Result<()> {
    {
        let _failing = failing_second_page(full_page());
        discover::discover(false).await?;
    }
    let http = failing_second_page(full_page());

    discover::discover(false).await?;

    http.assert_not_sent(|request| !request.url().contains("npmjs.org") && request.url().contains("ecosyste.ms"));
    http.assert_sent(|request| request.url().contains("npmjs.org") && request.url().ends_with("&page=2"));
    Ok(())
}

#[laravel::test(app = shallow)]
async fn a_week_old_ranking_is_read_again(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    {
        let _failing = failing_second_page(full_page());
        discover::discover(false).await?;
    }
    app.travel(7.days());
    let http = faked(|_: &Request| "[]".to_owned());

    discover::discover(false).await?;

    http.assert_sent(first_npm_page);
    Ok(())
}

#[laravel::test(app = shallow)]
async fn the_scheduled_discovery_resumes_an_interrupted_run_and_then_waits_a_week(
    app: Application,
) -> laravel::Result<()> {
    app.freeze_time();
    {
        let _failing = failing_second_page(full_page());
        console::discover_catalogue().await?;
    }
    let http = faked(|_: &Request| "[]".to_owned());
    app.travel(5.hours());
    console::discover_catalogue().await?;
    http.assert_nothing_sent();

    app.travel(2.hours());
    console::discover_catalogue().await?;
    http.assert_sent(|request| request.url().contains("npmjs.org") && request.url().ends_with("&page=2"));
    http.assert_not_sent(first_npm_page);

    let http = faked(|_: &Request| "[]".to_owned());
    app.travel(6.days());
    console::discover_catalogue().await?;
    http.assert_nothing_sent();
    app.travel(2.days());
    console::discover_catalogue().await?;
    http.assert_sent(first_npm_page);
    Ok(())
}

/// [`ranking`], with GitHub failing every query that names a repository `broken*`.
fn broken(names: &[&str]) -> HttpFake {
    let rows: Vec<(String, String)> = names
        .iter()
        .map(|name| ((*name).to_owned(), format!("acme/{name}")))
        .collect();
    let rows: Vec<(&str, &str)> = rows.iter().map(|(name, repo)| (name.as_str(), repo.as_str())).collect();
    let body = packages(&rows);
    client::fake()
        .with("packages.ecosyste.ms/*", move |request: &Request| {
            match request.url().contains("/registries/npmjs.org/") {
                true => client::response().body(body.clone()),
                false => client::response().body("[]"),
            }
        })
        .with(
            "api.github.com/graphql",
            |request: &Request| match request.data()["query"].as_str().is_some_and(|q| q.contains("\"broken")) {
                true => client::response().status(502),
                false => client::response()
                    .header("content-type", "application/json")
                    .body(answer(request).to_string()),
            },
        )
}

#[laravel::test(app = discovering)]
async fn a_query_github_cannot_answer_costs_only_its_repository(_app: Application) -> laravel::Result<()> {
    let _http = broken(&["widget", "broken", "other"]);

    let report = discover::discover(false).await?;

    assert_eq!(report.added, ["acme/widget", "acme/other"]);
    assert_eq!(skipped(&report), [("acme/broken", "GitHub did not answer")]);
    assert_eq!(Candidate::query().count().await?, 2, "it is asked again");
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_github_that_answers_nothing_is_not_asked_for_ever(_app: Application) -> laravel::Result<()> {
    let names: Vec<String> = (0..90).map(|n| format!("broken{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let http = broken(&names);

    let report = discover::discover(false).await?;

    assert_eq!(report.skipped.len(), 90);
    // 12 ranking pages and 10 queries.
    http.assert_sent_count(22);
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_takedown_under_the_old_name_holds_a_new_name_decided_first(_app: Application) -> laravel::Result<()> {
    create!(Takedown {
        slug: "/acme/relocated",
        repo_url: "https://github.com/acme/relocated",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
        created_at: laravel::now().timestamp(),
    })
    .await?;
    let _http = ranking(&["elsewhere", "relocated"]);

    discover::discover(false).await?;

    let row = candidate("acme/elsewhere").await?;
    assert_eq!(row.status, CandidateStatus::Skipped);
    assert_eq!(row.reason.as_deref(), Some("removed at the owner's request"));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_catalogued_librarys_new_name_is_held(_app: Application) -> laravel::Result<()> {
    github_library("/acme/moved", LibraryState::Active).await?;
    github_library("/acme/relocated", LibraryState::Active).await?;
    create!(Takedown {
        slug: "/acme/relocated",
        repo_url: "https://github.com/acme/relocated",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
        created_at: laravel::now().timestamp(),
    })
    .await?;
    let _http = ranking(&["newname", "elsewhere"]);

    let report = discover::discover(false).await?;

    assert!(report.added.is_empty(), "{report:?}");
    let row = candidate("acme/newname").await?;
    assert_eq!(row.status, CandidateStatus::Skipped);
    assert_eq!(row.reason.as_deref(), Some("already registered as /acme/moved"));
    assert_eq!(
        candidate("acme/elsewhere").await?.reason.as_deref(),
        Some("removed at the owner's request")
    );
    Ok(())
}

#[laravel::test(app = discovering)]
async fn dry_run_writes_nothing(_app: Application) -> laravel::Result<()> {
    let full = full_page();
    let http = faked(move |_: &Request| full.clone());

    let report = discover::discover(true).await?;

    assert_eq!(report.added, ["acme/widget"]);
    assert_eq!(Candidate::query().count().await?, 0);
    assert_eq!(FeedCursor::query().count().await?, 0);
    assert!(counters::day(laravel::time::today()).await?.is_empty());
    http.assert_not_sent(|request| request.url().ends_with("&page=4"));
    http.assert_sent(|request| request.url().ends_with("&page=3"));
    // Three pages of each registry in all, and one query.
    http.assert_sent_count(22);
    Ok(())
}

#[laravel::test]
async fn off_means_off(app: Application) -> laravel::Result<()> {
    let http = client::fake();

    let report = discover::discover(false).await?;
    app.command("catalogue:discover")
        .await
        .assert_successful()
        .assert_output_contains("CATALOGUE_DISCOVER is off");

    assert_eq!(report.stopped.as_deref(), Some("CATALOGUE_DISCOVER is off"));
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = discovering)]
async fn the_command_reports_and_takes_one_registry(app: Application) -> laravel::Result<()> {
    let http = ranking(&["widget", "forked"]);

    app.command("catalogue:discover --dry-run --registry npm")
        .await
        .assert_successful()
        .assert_output_contains("would add acme/widget")
        .assert_output_contains("a fork");

    http.assert_not_sent(|request| request.url().contains("pypi.org"));
    let _ = app
        .command("catalogue:discover --registry nonsense")
        .await
        .assert_failed();
    Ok(())
}

#[laravel::test]
async fn week_tokens_sums_stats(app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[("docs/a.md", "# Alpha\n\nAlpha explains routing requests to handlers.\n")]);
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    let _http = support::fake_embeddings();
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    // Every vector of a forced rerun is reused, so nothing more is sent to the provider.
    app.workflow(IndexLibraryVersion::forced(registered.version.id))
        .await
        .assert_completed();
    let tokens = db::query!("SELECT MAX((stats->>'tokens')::bigint) FROM index_runs")
        .scalar::<i64>()
        .await?
        .expect("the run's tokens");
    assert!(tokens > 0);

    assert_eq!(discover::week_tokens().await?, tokens.unsigned_abs());
    app.travel(8.days());
    assert_eq!(discover::week_tokens().await?, 0);
    Ok(())
}

/// One guard case: the settings that would pass every guard, then `failing` over them.
fn guarded(failing: &[&str]) -> Application {
    let disk = std::env::temp_dir().display().to_string();
    let mut envs = vec![
        ("LIBRARY_CAP", "0"),
        ("SEED_RESERVE", "1"),
        ("SEED_MAX_DB_BYTES", "0"),
        ("CATALOGUE_WEEKLY_TOKENS", "1000"),
        ("CATALOGUE_DISK_PATH", disk.as_str()),
        ("CATALOGUE_MIN_FREE_BYTES", "1"),
        ("CATALOGUE_MAX_PER_WEEK", "200"),
    ];
    envs.extend(
        failing
            .iter()
            .map(|setting| setting.split_once('=').expect("NAME=value")),
    );
    app::testing::configure().with_envs(envs).create()
}

macro_rules! guard_cases {
    ($($name:ident: [$($failing:literal),*] => $reason:expr,)*) => {
        mod guard_order_and_reasons {
            use super::*;
            $(
                mod $name {
                    use super::*;

                    fn app() -> Application {
                        guarded(&[$($failing),*])
                    }

                    #[laravel::test(app = app)]
                    async fn reason(_app: Application) -> laravel::Result<()> {
                        let reason = discover::guard(1).await?;
                        let expected: Option<&str> = $reason;
                        match expected {
                            Some(expected) => assert!(
                                reason.as_deref().is_some_and(|reason| reason.starts_with(expected)),
                                "{reason:?}"
                            ),
                            None => assert_eq!(reason, None),
                        }
                        Ok(())
                    }
                }
            )*
        }
    };
}

guard_cases! {
    all_pass: [] => None,
    cap: ["LIBRARY_CAP=1"] => Some("LIBRARY_CAP"),
    db_bytes: ["SEED_MAX_DB_BYTES=1"] => Some("SEED_MAX_DB_BYTES"),
    tokens: ["CATALOGUE_WEEKLY_TOKENS=0"] => Some("CATALOGUE_WEEKLY_TOKENS"),
    disk: ["CATALOGUE_MIN_FREE_BYTES=1000000000000000000"] => Some("CATALOGUE_MIN_FREE_BYTES"),
    per_week: ["CATALOGUE_MAX_PER_WEEK=0"] => Some("CATALOGUE_MAX_PER_WEEK"),
    guard_with_unset_disk_path_refuses: ["CATALOGUE_DISK_PATH="] => Some("CATALOGUE_DISK_PATH"),
    unreadable_disk_path: ["CATALOGUE_DISK_PATH=/nonexistent/context9"] => Some("CATALOGUE_DISK_PATH"),
    from_cap: ["LIBRARY_CAP=1", "SEED_MAX_DB_BYTES=1", "CATALOGUE_WEEKLY_TOKENS=0", "CATALOGUE_DISK_PATH=", "CATALOGUE_MAX_PER_WEEK=0"] => Some("LIBRARY_CAP"),
    from_db_bytes: ["SEED_MAX_DB_BYTES=1", "CATALOGUE_WEEKLY_TOKENS=0", "CATALOGUE_DISK_PATH=", "CATALOGUE_MAX_PER_WEEK=0"] => Some("SEED_MAX_DB_BYTES"),
    from_tokens: ["CATALOGUE_WEEKLY_TOKENS=0", "CATALOGUE_DISK_PATH=", "CATALOGUE_MAX_PER_WEEK=0"] => Some("CATALOGUE_WEEKLY_TOKENS"),
    from_disk: ["CATALOGUE_DISK_PATH=", "CATALOGUE_MAX_PER_WEEK=0"] => Some("CATALOGUE_DISK_PATH"),
}

fn weekly() -> Application {
    guarded(&["LIBRARY_CAP=3", "CATALOGUE_MAX_PER_WEEK=2"])
}

#[laravel::test(app = weekly)]
async fn guards_count_what_would_be_added_and_what_was_queued(app: Application) -> laravel::Result<()> {
    github_library("/acme/held", LibraryState::Active).await?;
    assert_eq!(discover::guard(1).await?, None);
    let cap = discover::guard(2).await?.expect("one place of two is taken");
    assert!(cap.starts_with("LIBRARY_CAP"), "{cap}");

    create!(Candidate {
        repo: "acme/queued",
        registries: json!([]),
        license: "MIT",
        stars: 100,
        sort_key: 1.0,
        status: CandidateStatus::Queued,
        reason: None,
        decided_at: laravel::now().timestamp(),
        retry_after: None,
    })
    .await?;
    assert_eq!(discover::guard(1).await?, None);
    github_library("/acme/second", LibraryState::Active).await?;
    let full = discover::guard(1).await?.expect("the cap");
    assert!(full.starts_with("LIBRARY_CAP"), "{full}");

    db::query!("DELETE FROM libraries").delete().await?;
    let week = discover::guard(2).await?.expect("one of two queued this week");
    assert!(week.starts_with("CATALOGUE_MAX_PER_WEEK"), "{week}");
    app.travel(8.days());
    assert_eq!(discover::guard(2).await?, None);
    Ok(())
}
