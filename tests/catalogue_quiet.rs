mod support;

use std::collections::HashMap;

use app::ingest::refresh;
use app::models::{Library, LibraryState, LibraryVersion, VersionState};
use app::seed::discover;
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};
use support::git::Repo;

/// Inside the list is 1.5 × (3 − 1) = 3 places; a ranking of one page is whole at 100 names.
fn discovering() -> Application {
    app::testing::configure()
        .with_envs([
            ("QUEUE_CONNECTION", "database"),
            ("CATALOGUE_DISCOVER", "true"),
            ("CATALOGUE_DEPTH_PAGES", "1"),
            ("GITHUB_TOKEN", "t"),
            ("LIBRARY_CAP", "3"),
            ("SEED_RESERVE", "1"),
        ])
        .create()
}

async fn library(name: &str) -> laravel::Result<Library> {
    create!(Library::factory() {
        slug: format!("/acme/{name}"),
        repo_url: format!("https://github.com/acme/{name}"),
        state: LibraryState::Active,
    })
    .await
}

/// `acme/<name>` for each name, in that order.
fn places(names: &[&str]) -> HashMap<String, f64> {
    names
        .iter()
        .zip(1u32..)
        .map(|(name, place)| (format!("acme/{name}"), f64::from(place)))
        .collect()
}

/// A marking as if the last one were long ago.
async fn mark(names: &[&str]) -> laravel::Result<discover::QuietRun> {
    db::query!("DELETE FROM feed_cursors WHERE feed = 'quiet:discover'")
        .delete()
        .await?;
    discover::mark_quiet(&places(names), false).await
}

/// `(out_of_list_runs, is quiet)`.
async fn state(name: &str) -> laravel::Result<(i32, bool)> {
    let library = Library::query()
        .filter(Library::slug.eq(format!("/acme/{name}")))
        .first_or_fail()
        .await?;
    Ok((library.out_of_list_runs, library.quiet_since.is_some()))
}

async fn queried(library: &Library, queries: i64) -> laravel::Result<()> {
    let (id, day) = (library.id, laravel::now().date());
    db::query!("INSERT INTO query_stats (library_id, day, queries) VALUES ({id}, {day}, {queries})")
        .insert()
        .await?;
    Ok(())
}

#[laravel::test(app = discovering)]
async fn three_runs_out_make_a_library_quiet(_app: Application) -> laravel::Result<()> {
    // Fourth of three places, third, and not listed.
    for name in ["beyond", "edge", "absent"] {
        library(name).await?;
    }
    let ranking = ["a", "b", "edge", "beyond"];

    for runs in 1..3 {
        let run = mark(&ranking).await?;
        assert_eq!((run.out, run.quieted.len()), (2, 0));
        assert_eq!(state("beyond").await?, (runs, false));
    }
    let mut third = mark(&ranking).await?;

    third.quieted.sort();
    assert_eq!(third.quieted, ["/acme/absent", "/acme/beyond"]);
    assert_eq!(state("beyond").await?, (3, true));
    assert_eq!(state("absent").await?, (3, true));
    assert_eq!(state("edge").await?, (0, false));
    assert!(mark(&ranking).await?.quieted.is_empty(), "it is quiet once");
    Ok(())
}

#[laravel::test(app = discovering)]
async fn marking_counts_at_most_once_in_six_days(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    library("widget").await?;
    discover::mark_quiet(&places(&[]), false).await?;

    app.travel(5.days());
    discover::mark_quiet(&places(&[]), false).await?;
    assert_eq!(state("widget").await?, (1, false));

    app.travel(2.days());
    discover::mark_quiet(&places(&[]), false).await?;
    assert_eq!(state("widget").await?, (2, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn ranking_again_clears_it(_app: Application) -> laravel::Result<()> {
    library("widget").await?;
    for _ in 0..3 {
        mark(&[]).await?;
    }
    assert_eq!(state("widget").await?, (3, true));

    mark(&["widget"]).await?;

    assert_eq!(state("widget").await?, (0, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_queried_library_is_never_quiet(_app: Application) -> laravel::Result<()> {
    let warm = library("warm").await?;
    let cool = library("cool").await?;
    queried(&warm, 10).await?;
    queried(&cool, 9).await?;

    for _ in 0..3 {
        mark(&[]).await?;
    }

    assert_eq!(state("warm").await?, (3, false));
    assert_eq!(state("cool").await?, (3, true));
    db::query!("UPDATE query_stats SET queries = 10 WHERE library_id = {cool.id}")
        .update()
        .await?;
    mark(&[]).await?;
    assert_eq!(state("cool").await?, (4, false), "queried again");
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_dry_run_marks_nothing(_app: Application) -> laravel::Result<()> {
    library("widget").await?;
    for _ in 0..2 {
        mark(&[]).await?;
    }

    let run = discover::mark_quiet(&places(&[]), true).await?;

    assert_eq!(run.quieted, ["/acme/widget"]);
    assert_eq!(state("widget").await?, (2, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn what_cannot_rank_is_left_alone(_app: Application) -> laravel::Result<()> {
    create!(Library::factory() {
        slug: "/gitlab.com/acme~widget",
        repo_url: "https://gitlab.com/acme/widget",
        state: LibraryState::Active,
    })
    .await?;
    create!(Library::factory() {
        slug: "/acme/gone",
        repo_url: "https://github.com/acme/gone",
        state: LibraryState::Disallowed,
    })
    .await?;

    assert_eq!(mark(&[]).await?.out, 0);
    Ok(())
}

/// `count` packages of each `acme/<name>`, in that order.
fn page(names: &[&str], count: usize) -> String {
    let rows: Vec<Value> = names
        .iter()
        .flat_map(|name| {
            (0..count).map(move |n| {
                json!({ "name": format!("{name}{n}"), "repository_url": format!("https://github.com/acme/{name}") })
            })
        })
        .collect();
    Value::from(rows).to_string()
}

/// Every ranking is `body`, but `registry`'s, which answers `status` with `other`. GitHub calls
/// `acme/moved` `acme/newname` now.
fn rankings(body: String, registry: &'static str, status: u16, other: String) -> HttpFake {
    client::fake()
        .with("packages.ecosyste.ms/*", move |request: &Request| {
            match request.url().contains(&format!("/registries/{registry}/")) {
                true => client::response().status(status).body(other.clone()),
                false => client::response().body(body.clone()),
            }
        })
        .with("api.github.com/graphql", |request: &Request| {
            let query = request.data()["query"].as_str().expect("a query").to_owned();
            let data: serde_json::Map<String, Value> = query
                .split("name: \"")
                .skip(1)
                .enumerate()
                .map(|(index, rest)| {
                    let name = match rest.split('"').next().expect("a name") {
                        "moved" => "newname",
                        name => name,
                    };
                    let meta = json!({
                        "nameWithOwner": format!("acme/{name}"),
                        "stargazerCount": 100,
                        "licenseInfo": { "spdxId": "MIT" },
                        "repositoryTopics": { "nodes": [] },
                        "root": { "entries": [{ "name": "docs", "type": "tree" }] },
                    });
                    (format!("r{index}"), meta)
                })
                .collect();
            json!({ "data": data })
        })
}

/// A full page that ranks `names` first, and enough repositories to fill the list's three places.
fn whole_page(names: &[&str]) -> String {
    let names: Vec<&str> = names.iter().copied().chain(["b", "c"]).collect();
    page(&names, 100_usize.div_ceil(names.len()))
}

fn whole(names: &[&str]) -> HttpFake {
    rankings(whole_page(names), "none", 200, String::new())
}

#[laravel::test(app = discovering)]
async fn a_full_discovery_marks(_app: Application) -> laravel::Result<()> {
    library("widget").await?;
    library("absent").await?;
    let _http = whole(&["widget"]);

    discover::discover(false).await?;

    assert_eq!(state("widget").await?, (0, false));
    assert_eq!(state("absent").await?, (1, false));
    discover::discover(true).await?;
    assert_eq!(state("absent").await?, (1, false), "a dry run");
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_list_shallower_than_the_catalogue_marks_nothing(app: Application) -> laravel::Result<()> {
    library("absent").await?;
    let _http = rankings(page(&["widget"], 100), "none", 200, String::new());

    let report = discover::discover(false).await?;
    app.command("catalogue:discover")
        .await
        .assert_successful()
        .assert_output_contains("CATALOGUE_DEPTH_PAGES");

    assert!(report.short_rankings.is_empty(), "{report:?}");
    assert!(report.unmarked.is_some(), "{report:?}");
    assert_eq!(state("absent").await?, (0, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_catalogued_librarys_new_name_ranks_for_it(_app: Application) -> laravel::Result<()> {
    library("moved").await?;
    let _http = whole(&["newname"]);

    discover::discover(false).await?;

    assert_eq!(state("moved").await?, (0, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_renamed_repository_ranks_for_its_library(app: Application) -> laravel::Result<()> {
    library("newname").await?;
    let _http = whole(&["moved"]);

    // The first run stores the old name's row; the next reads it without asking again.
    for _ in 0..2 {
        app.travel(7.days());
        discover::discover(false).await?;
        assert_eq!(state("newname").await?, (0, false));
    }
    Ok(())
}

#[laravel::test(app = discovering)]
async fn a_partial_run_marks_nothing(app: Application) -> laravel::Result<()> {
    library("absent").await?;
    {
        let _failing = rankings(whole_page(&["widget"]), "pypi.org", 503, String::new());
        discover::discover(false).await?;
    }
    for (registry, short) in [("pypi.org", "[]".to_owned()), ("npmjs.org", page(&["widget"], 99))] {
        // A week on, so that nothing stored is resumed.
        app.travel(7.days());
        let _http = rankings(whole_page(&["widget"]), registry, 200, short);
        let report = discover::discover(false).await?;
        assert_eq!(
            report.short_rankings,
            [if registry == "pypi.org" { "pypi" } else { "npm" }]
        );
    }
    let _http = whole(&["widget"]);
    app.command("catalogue:discover --registry npm")
        .await
        .assert_successful();

    assert_eq!(state("absent").await?, (0, false));
    Ok(())
}

#[laravel::test(app = discovering)]
async fn quiet_libraries_are_not_deleted_and_still_refresh(app: Application) -> laravel::Result<()> {
    app.freeze_time();
    let repo = Repo::new(&[("docs/a.md", "# Alpha\n")]);
    let mut widget = library("widget").await?;
    let version = create!(LibraryVersion::factory() {
        library_id: widget.id,
        is_default: true,
        state: VersionState::Finalized,
        generation: 1,
        checked_at: Some(laravel::now().timestamp()),
    })
    .await?;
    for _ in 0..3 {
        mark(&[]).await?;
    }
    assert_eq!(state("widget").await?, (3, true));
    update!(widget { repo_url: repo.url() }).await?;

    app.travel(167.hours());
    assert_eq!(refresh::run_due().await?.checked, 0);
    app.travel(1.hours());
    assert_eq!(refresh::run_due().await?.checked, 1);

    let widget = Library::find_or_fail(widget.id).await?;
    assert_eq!(widget.state, LibraryState::Active);
    assert!(LibraryVersion::find(version.id).await?.is_some());
    Ok(())
}
