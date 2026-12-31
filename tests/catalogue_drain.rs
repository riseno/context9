use app::ingest::register;
use app::models::{
    Candidate, CandidateStatus, Library, LibraryKind, LibraryPackage, LibraryState, LibraryVersion, Takedown,
    VersionState,
};
use app::seed::discover;
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::task;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::json;

/// Every guard passes; `extra` wins. Starts stay in the `jobs` table.
fn app_with(extra: &[(&str, &str)]) -> Application {
    let disk = std::env::temp_dir().display().to_string();
    app::testing::configure()
        .with_envs([
            ("QUEUE_CONNECTION", "database"),
            ("GITHUB_TOKEN", "t"),
            ("CATALOGUE_DISCOVER", "true"),
            ("CATALOGUE_WEEKLY_TOKENS", "1000"),
            ("CATALOGUE_DISK_PATH", disk.as_str()),
            ("CATALOGUE_MIN_FREE_BYTES", "1"),
            ("LIBRARY_CAP", "0"),
            ("SEED_RESERVE", "1"),
            ("SEED_MAX_DB_BYTES", "0"),
        ])
        .with_envs(extra.iter().copied())
        .create()
}

fn draining() -> Application {
    app_with(&[])
}

/// `acme/archived` is archived, `acme/moved` is `acme/newname` now, a `blocked*` one is refused for
/// legal reasons, `acme/limited` meets the rate limit; every other repository is fine.
fn github() -> HttpFake {
    client::fake().with("api.github.com/repos/*", |request: &Request| {
        let name = request.url().rsplit('/').next().unwrap_or_default().to_owned();
        if name == "limited" {
            return client::response().status(403).header("x-ratelimit-remaining", "0");
        }
        if name.starts_with("blocked") {
            return client::response().status(451);
        }
        if name == "moved" {
            return client::response()
                .status(301)
                .header("location", "https://api.github.com/repos/acme/newname");
        }
        client::response().header("content-type", "application/json").body(
            json!({
                "license": { "spdx_id": "MIT" },
                "stargazers_count": 2000,
                "archived": name == "archived",
                "private": false,
                "full_name": format!("Acme/{name}"),
            })
            .to_string(),
        )
    })
}

/// Candidates `acme/<name>`, best first, each shipping the npm package `<name>`.
async fn found(names: &[&str]) -> laravel::Result<()> {
    for (place, name) in names.iter().enumerate().rev() {
        create!(Candidate {
            repo: format!("acme/{name}"),
            registries: json!([{ "registry": "npm", "name": name, "rank": 1 }]),
            license: "MIT",
            stars: 2000,
            sort_key: place as f64 + 1.0,
            status: CandidateStatus::Found,
            reason: None,
            decided_at: laravel::now().minus(20.days()).timestamp(),
            retry_after: None,
        })
        .await?;
    }
    Ok(())
}

async fn candidate(name: &str) -> laravel::Result<Candidate> {
    Candidate::query()
        .filter(Candidate::repo.eq(format!("acme/{name}")))
        .first_or_fail()
        .await
}

async fn slugs() -> laravel::Result<Vec<String>> {
    let libraries = Library::query().order_by(Library::id).get().await?;
    Ok(libraries.into_iter().map(|library| library.slug).collect())
}

async fn finish_one() -> laravel::Result<()> {
    let mut version = LibraryVersion::query()
        .filter(LibraryVersion::state.eq(VersionState::Queued))
        .order_by(LibraryVersion::id)
        .first_or_fail()
        .await?;
    update!(version {
        state: VersionState::Finalized,
        generation: 1
    })
    .await?;
    Ok(())
}

#[laravel::test(app = draining)]
async fn queues_up_to_max_inflight_and_no_more(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a", "b", "c"]).await?;

    let run = discover::drain(false).await?;

    assert_eq!(run.queued, ["acme/a", "acme/b"]);
    assert_eq!((run.waiting, run.stopped), (1, None));
    assert_eq!(slugs().await?, ["/acme/a", "/acme/b"]);
    app.assert_database_count("jobs", 2).await;
    let queued = candidate("a").await?;
    assert_eq!(queued.status, CandidateStatus::Queued);
    assert!(queued.decided_at > laravel::now().minus(1.days()).timestamp());
    let packages = LibraryPackage::query().order_by(LibraryPackage::id).get().await?;
    let packages: Vec<_> = packages
        .iter()
        .map(|p| (p.registry.as_str(), p.name.as_str()))
        .collect();
    assert_eq!(packages, [("npm", "a"), ("npm", "b")]);

    assert!(discover::drain(false).await?.queued.is_empty());
    app.assert_database_count("jobs", 2).await;
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_finished_run_makes_room_on_the_next_tick(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a", "b", "c", "d"]).await?;
    discover::drain(false).await?;

    finish_one().await?;

    assert_eq!(discover::drain(false).await?.queued, ["acme/c"]);
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_takedown_after_discovery_is_honoured(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a", "archived", "b"]).await?;
    create!(Takedown {
        slug: "/acme/a",
        repo_url: "https://github.com/acme/a",
        reason: "asked",
        requested_by: "an issue",
    })
    .await?;

    let run = discover::drain(false).await?;

    assert_eq!(run.queued, ["acme/b"]);
    assert_eq!(slugs().await?, ["/acme/b"]);
    app.assert_database_count("jobs", 1).await;
    let taken = candidate("a").await?;
    assert_eq!(taken.status, CandidateStatus::Skipped);
    assert_eq!(taken.reason.as_deref(), Some("removed at the owner's request"));
    assert!(taken.retry_after.is_some());
    let archived = candidate("archived").await?;
    assert_eq!(archived.reason.as_deref(), Some("repository is archived"));
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_library_registered_by_hand_is_not_queued(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a"]).await?;
    create!(Library::factory() { slug: "/acme/a", state: LibraryState::Active }).await?;

    assert!(discover::drain(false).await?.queued.is_empty());

    let row = candidate("a").await?;
    assert_eq!(row.reason.as_deref(), Some("already registered as /acme/a"));
    app.assert_database_count("jobs", 0).await;
    Ok(())
}

fn weekly_one() -> Application {
    app_with(&[("CATALOGUE_MAX_PER_WEEK", "1")])
}

fn one_place() -> Application {
    app_with(&[("LIBRARY_CAP", "2")])
}

#[laravel::test(app = weekly_one)]
async fn a_full_guard_queues_nothing_and_says_why(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a", "b"]).await?;
    // The first tick fills the week.
    assert_eq!(discover::drain(false).await?.queued, ["acme/a"]);

    let run = discover::drain(false).await?;

    assert!(run.queued.is_empty());
    assert_eq!(run.waiting, 1);
    let why = run.stopped.expect("why");
    assert!(why.starts_with("CATALOGUE_MAX_PER_WEEK"), "{why}");
    assert_eq!(candidate("b").await?.status, CandidateStatus::Found);
    Ok(())
}

#[laravel::test(app = one_place)]
async fn the_cap_counts_what_this_tick_queued(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a", "b"]).await?;

    let dry = discover::drain(true).await?;
    let run = discover::drain(false).await?;

    for run in [dry, run] {
        assert_eq!(run.queued, ["acme/a"]);
        let why = run.stopped.expect("why");
        assert!(why.starts_with("LIBRARY_CAP"), "{why}");
    }
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_failed_add_is_skipped_with_its_reason(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["bad", "b"]).await?;
    db::query!("ALTER TABLE libraries ADD CONSTRAINT refuse CHECK (slug <> '/acme/bad')")
        .statement()
        .await?;

    let run = discover::drain(false).await?;

    assert_eq!(run.queued, ["acme/b"]);
    let row = candidate("bad").await?;
    assert_eq!(row.status, CandidateStatus::Skipped);
    assert!(
        row.reason.as_deref().is_some_and(|reason| reason.contains("refuse")),
        "{:?}",
        row.reason
    );
    assert!(row.retry_after.is_some());
    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_renamed_repository_is_skipped_under_its_new_name(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["moved", "b"]).await?;

    assert_eq!(discover::drain(false).await?.queued, ["acme/b"]);

    let row = candidate("moved").await?;
    assert_eq!(row.status, CandidateStatus::Skipped);
    assert_eq!(row.reason.as_deref(), Some("renamed to acme/newname"));
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_repository_github_refuses_is_passed_over(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["blocked", "b"]).await?;

    let run = discover::drain(false).await?;

    assert_eq!(run.queued, ["acme/b"]);
    assert_eq!(run.stopped, None);
    assert_eq!(candidate("blocked").await?.status, CandidateStatus::Found);
    Ok(())
}

#[laravel::test(app = draining)]
async fn refusals_in_a_row_end_the_tick(_app: Application) -> laravel::Result<()> {
    let http = github();
    found(&[
        "blocked1", "blocked2", "blocked3", "blocked4", "blocked5", "blocked6", "b",
    ])
    .await?;

    let run = discover::drain(false).await?;

    assert!(run.queued.is_empty());
    let why = run.stopped.expect("why");
    assert!(why.starts_with("GitHub"), "{why}");
    http.assert_sent_count(5);
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_rate_limit_ends_the_tick(_app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["limited", "b"]).await?;

    let run = discover::drain(false).await?;

    assert!(run.queued.is_empty());
    let why = run.stopped.expect("why");
    assert!(why.contains("rate limit"), "{why}");
    assert_eq!(candidate("limited").await?.status, CandidateStatus::Found);
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_takedown_under_an_old_name_holds_the_new_names_candidate(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["old", "a"]).await?;
    db::query!(
        "UPDATE catalogue_candidates SET status = 'skipped', reason = 'renamed to acme/a' WHERE repo = 'acme/old'"
    )
    .update()
    .await?;
    create!(Takedown {
        slug: "/acme/old",
        repo_url: "https://github.com/acme/old",
        reason: "asked",
        requested_by: "an issue",
    })
    .await?;

    assert!(discover::drain(false).await?.queued.is_empty());

    let row = candidate("a").await?;
    assert_eq!(row.reason.as_deref(), Some("removed at the owner's request"));
    app.assert_database_count("jobs", 0).await;
    Ok(())
}

#[laravel::test(app = draining)]
async fn two_ticks_at_once_queue_the_candidate_once(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["a"]).await?;

    let (first, second) = task::join!(discover::drain(false), discover::drain(false));

    assert_eq!(first?.queued.len() + second?.queued.len(), 1);
    assert_eq!(slugs().await?, ["/acme/a"]);
    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_queued_library_left_without_a_run_gets_one(app: Application) -> laravel::Result<()> {
    found(&["a"]).await?;
    // As when the process stops between the commit that queued it and the start of its run.
    register::register(LibraryKind::Git, "acme/a", None, None)
        .await
        .expect("registered");
    db::query!("UPDATE catalogue_candidates SET status = 'queued'")
        .update()
        .await?;

    discover::drain(false).await?;
    discover::drain(false).await?;

    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test]
async fn off_means_off(app: Application) -> laravel::Result<()> {
    let http = client::fake();
    found(&["a"]).await?;

    let run = discover::drain(false).await?;
    app.command("catalogue:drain")
        .await
        .assert_successful()
        .assert_output_contains("CATALOGUE_DISCOVER is off");

    assert_eq!(run.stopped.as_deref(), Some("CATALOGUE_DISCOVER is off"));
    assert_eq!(slugs().await?, Vec::<String>::new());
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = draining)]
async fn a_dry_run_says_what_it_would_queue_and_writes_nothing(app: Application) -> laravel::Result<()> {
    let _http = github();
    found(&["archived", "a", "b", "c"]).await?;

    app.command("catalogue:drain --dry-run")
        .await
        .assert_successful()
        .assert_output_contains("would queue acme/a")
        .assert_output_contains("would queue acme/b")
        .assert_output_contains("2 would queue, 2 waiting");

    assert_eq!(slugs().await?, Vec::<String>::new());
    assert_eq!(candidate("archived").await?.status, CandidateStatus::Found);
    app.assert_database_count("jobs", 0).await;
    Ok(())
}
