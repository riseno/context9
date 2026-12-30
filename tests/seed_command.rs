mod support;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use app::ingest::register;
use app::models::{IndexRun, Library, LibraryKind, LibraryOrigin, LibraryVersion, Takedown, VersionState};
use app::seed::Throttle;
use async_trait::async_trait;
use laravel::db;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};

/// Starts stay in the `jobs` table, so a queued run is counted and never run.
fn app_with(envs: &[(&str, &str)]) -> Application {
    app::testing::configure()
        .with_envs([("QUEUE_CONNECTION", "database"), ("GITHUB_TOKEN", "test-token")])
        .with_envs(envs.iter().copied())
        .create()
}

fn seeding() -> Application {
    app_with(&[("LIBRARY_CAP", "0")])
}

fn capped() -> Application {
    app_with(&[("LIBRARY_CAP", "10")])
}

/// What the repository's name says GitHub answers about it.
fn github() -> HttpFake {
    client::fake().with("api.github.com/repos/*", |request: &Request| {
        let name = request.url().rsplit('/').next().unwrap_or_default().to_owned();
        match name.as_str() {
            "limited" => client::response().status(403),
            "gone" => client::response().status(404),
            _ => {
                let spdx = if name == "unlicensed" {
                    Value::Null
                } else {
                    json!("MIT")
                };
                client::response().header("content-type", "application/json").body(
                    json!({
                        "license": { "spdx_id": spdx },
                        "stargazers_count": 2000,
                        "archived": name == "archived",
                        "private": name == "private",
                    })
                    .to_string(),
                )
            }
        }
    })
}

/// A worker that finishes the oldest run in flight each time the seeder waits for one.
#[derive(Default)]
struct Worker {
    /// How many versions were in flight at each wait.
    seen: Mutex<Vec<usize>>,
    meanwhile: Option<Meanwhile>,
    /// Each wait moves this application's clock by the 15 seconds a real one takes.
    clock: Option<Application>,
    /// No run finishes.
    stuck: bool,
}

/// What someone else does while the seeder waits.
enum Meanwhile {
    AddsALibrary,
    TakesDown(&'static str),
}

#[async_trait]
impl Throttle for Worker {
    async fn wait(&self) {
        match self.meanwhile {
            Some(Meanwhile::AddsALibrary) => unqueued("other/lib").await.unwrap(),
            Some(Meanwhile::TakesDown(repo_url)) => take_down(repo_url).await.unwrap(),
            None => {}
        }
        if let Some(app) = &self.clock {
            app.travel(15.seconds());
        }
        let flying = in_flight().await;
        self.seen.lock().unwrap().push(flying.len());
        if self.stuck {
            return;
        }
        let mut oldest = flying.into_iter().next().expect("a run to wait for");
        update!(oldest {
            state: VersionState::Finalized,
            generation: 1
        })
        .await
        .unwrap();
    }
}

fn worker(app: &Application) -> Arc<Worker> {
    swap(app, None)
}

/// A worker on a clock that stands still but for its waits.
fn timed(app: &Application, stuck: bool) -> Arc<Worker> {
    app.freeze_time();
    install(
        app,
        Worker {
            clock: Some(app.clone()),
            stuck,
            ..Worker::default()
        },
    )
}

fn swap(app: &Application, meanwhile: Option<Meanwhile>) -> Arc<Worker> {
    install(
        app,
        Worker {
            meanwhile,
            ..Worker::default()
        },
    )
}

fn install(app: &Application, worker: Worker) -> Arc<Worker> {
    let worker = Arc::new(worker);
    app.swap_as(Arc::clone(&worker) as Arc<dyn Throttle>);
    worker
}

async fn in_flight() -> Vec<LibraryVersion> {
    LibraryVersion::query()
        .filter(LibraryVersion::state.is_in([VersionState::Queued, VersionState::Indexing]))
        .order_by(LibraryVersion::id)
        .get()
        .await
        .unwrap()
}

/// A seed list of `acme/<name>` entries, in a file of its own.
struct List(PathBuf);

impl List {
    fn new(test: &str, names: &[&str]) -> List {
        let npm: Vec<_> = names.iter().map(|name| (*name, "npm")).collect();
        List::of(test, &npm)
    }

    /// Entries of `(name, registry)`.
    fn of(test: &str, names: &[(&str, &str)]) -> List {
        let entries: Vec<Value> = names
            .iter()
            .enumerate()
            .map(|(place, (name, registry))| {
                json!({
                    "repo": format!("acme/{name}"),
                    "registries": [{ "registry": registry, "name": name, "rank": place + 1 }],
                    "docsUrl": format!("https://{name}.test/"),
                    "license": "MIT",
                    "stars": 2000,
                })
            })
            .collect();
        let path = std::env::temp_dir().join(format!("context9-seed-{}-{test}.json", std::process::id()));
        std::fs::write(
            &path,
            json!({ "generated": "2026-12-26", "entries": entries }).to_string(),
        )
        .unwrap();
        List(path)
    }

    /// `library:seed` on this list.
    fn command(&self, options: &str) -> String {
        format!("library:seed --file {} {options}", self.0.display())
    }
}

impl Drop for List {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

const SIX: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
const EIGHT: [&str; 8] = ["a", "b", "c", "d", "e", "f", "g", "h"];

async fn slugs() -> laravel::Result<Vec<String>> {
    let libraries = Library::query().order_by(Library::id).get().await?;
    Ok(libraries.into_iter().map(|library| library.slug).collect())
}

fn acme(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| format!("/acme/{name}")).collect()
}

/// The operator's library with no run started for it.
async fn unqueued(repo: &str) -> laravel::Result<()> {
    register::register(LibraryKind::Git, repo, None, None)
        .await
        .map(drop)
        .map_err(|error| laravel::Error::msg(error.to_string()))
}

async fn take_down(repo_url: &str) -> laravel::Result<()> {
    create!(Takedown {
        slug: "/elsewhere/a",
        repo_url,
        reason: "asked",
        requested_by: "an issue",
    })
    .await?;
    Ok(())
}

async fn version_of(slug: &str) -> laravel::Result<LibraryVersion> {
    let library = Library::query().filter(Library::slug.eq(slug)).first_or_fail().await?;
    library.versions().first_or_fail().await
}

#[laravel::test(app = seeding)]
async fn a_dry_run_changes_nothing(app: Application) -> laravel::Result<()> {
    let _http = github();
    let worker = worker(&app);
    let list = List::new("dry", &["a", "unlicensed", "c"]);

    app.command(&list.command("--dry-run --max-inflight 1"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: would add")
        .assert_output_contains("/acme/unlicensed: failed: licence none")
        .assert_output_contains("2 would be added, 1 failed, 0 deferred");

    assert_eq!(slugs().await?, Vec::<String>::new());
    app.assert_database_count("jobs", 0).await;
    assert!(worker.seen.lock().unwrap().is_empty());
    Ok(())
}

#[laravel::test(app = seeding)]
async fn entries_register_in_list_order_as_operator_libraries(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("order", &["b", "a"]);
    let titled = std::fs::read_to_string(&list.0)?.replacen("\"stars\"", "\"title\":\"Bee\",\"stars\"", 1);
    std::fs::write(&list.0, titled)?;

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("2 added, 0 failed, 0 deferred");

    let added = Library::query().order_by(Library::id).get().await?;
    let added: Vec<_> = added
        .iter()
        .map(|library| {
            (
                library.slug.as_str(),
                library.title.as_str(),
                library.docs_url.as_deref(),
                library.origin,
            )
        })
        .collect();
    let operator = LibraryOrigin::Operator;
    assert_eq!(
        added,
        [
            ("/acme/b", "Bee", Some("https://b.test/"), operator),
            ("/acme/a", "a", Some("https://a.test/"), operator),
        ]
    );
    app.assert_database_count("jobs", 2).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_second_run_adds_nothing(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("twice", &["a", "b"]);
    app.command(&list.command("")).await.assert_successful();

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: skipped (exists)")
        .assert_output_contains("0 added");

    assert_eq!(slugs().await?, acme(&["a", "b"]));
    app.assert_database_count("jobs", 2).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn an_interrupted_run_resumes(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("resume", &SIX);

    app.command(&list.command("--limit 3")).await.assert_successful();
    assert_eq!(slugs().await?, acme(&SIX[..3]));

    app.command(&list.command("--limit 3")).await.assert_successful();
    assert_eq!(slugs().await?, acme(&SIX));
    Ok(())
}

/// Interrupted between the registration and the queueing of its run.
#[laravel::test(app = seeding)]
async fn a_registration_left_without_a_run_is_queued_again(app: Application) -> laravel::Result<()> {
    let _http = github();
    let worker = worker(&app);
    let list = List::new("orphan", &["a", "b"]);
    unqueued("acme/b").await?;

    app.command(&list.command("--max-inflight 1")).await.assert_successful();

    // `b` got its run before the seeder waited for room to add `a`.
    assert_eq!(*worker.seen.lock().unwrap(), [1]);
    app.assert_database_count("jobs", 2).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_failed_registration_leaves_nothing(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("atomic", &["a"]);
    db::query!("ALTER TABLE library_versions ADD CONSTRAINT refuse CHECK (label <> 'latest')")
        .statement()
        .await?;

    app.command(&list.command("")).await.assert_failed();

    assert_eq!(slugs().await?, Vec::<String>::new());
    Ok(())
}

#[laravel::test(app = capped)]
async fn it_stops_at_cap_minus_reserve_and_says_how_many_wait(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("cap", &EIGHT);

    app.command(&list.command("--reserve 4"))
        .await
        .assert_successful()
        .assert_output_contains("stopped at the cap: 6 added, 2 waiting");

    assert_eq!(slugs().await?, acme(&EIGHT[..6]));
    Ok(())
}

#[laravel::test(app = capped)]
async fn reserve_zero_fills_the_cap(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k"];
    let list = List::new("reserve0", &names);

    app.command(&list.command("--reserve 0"))
        .await
        .assert_successful()
        .assert_output_contains("stopped at the cap: 10 added, 1 waiting");

    assert_eq!(Library::counted().await?, 10);
    Ok(())
}

fn cap_of_three() -> Application {
    app_with(&[("LIBRARY_CAP", "3")])
}

/// The operator's library, off the list, whose default version failed at `generation`.
async fn errored(generation: i32) -> laravel::Result<Library> {
    let library = Library::factory().create().await?;
    create!(LibraryVersion::factory() { library: &library, state: VersionState::Error, generation }).await?;
    Ok(library)
}

#[laravel::test(app = cap_of_three)]
async fn a_failed_first_run_holds_no_place(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    for _ in 0..3 {
        errored(0).await?;
    }
    let list = List::new("unheld", &["a", "b", "c", "d"]);

    app.command(&list.command("--reserve 0"))
        .await
        .assert_successful()
        .assert_output_contains("stopped at the cap: 3 added, 1 waiting");

    assert_eq!(Library::counted().await?, 3);
    Ok(())
}

#[laravel::test(app = cap_of_three)]
async fn a_served_library_whose_reindex_failed_keeps_its_place(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    errored(1).await?;
    let list = List::new("held", &["a", "b", "c"]);

    app.command(&list.command("--reserve 0"))
        .await
        .assert_successful()
        .assert_output_contains("stopped at the cap: 2 added, 1 waiting");
    Ok(())
}

#[laravel::test(app = cap_of_three)]
async fn a_retry_needs_a_free_place(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("no-place", &["a", "b"]);
    for repo in ["acme/a", "acme/b"] {
        unqueued(repo).await?;
    }
    for slug in ["/acme/a", "/acme/b"] {
        let mut version = version_of(slug).await?;
        update!(version {
            state: VersionState::Error
        })
        .await?;
    }
    errored(1).await?;
    errored(1).await?;

    // One place for two: a dry run says so too, and changes nothing.
    app.command(&list.command("--retry-failed --reserve 0 --dry-run"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: would queue again")
        .assert_output_contains("/acme/b: not retried, no place free");
    app.assert_database_count("jobs", 0).await;

    app.command(&list.command("--retry-failed --reserve 0"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: queued again")
        .assert_output_contains("/acme/b: not retried, no place free");

    app.assert_database_count("jobs", 1).await;
    assert_eq!(version_of("/acme/b").await?.state, VersionState::Error);
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_disallowed_library_is_never_added(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("disallowed", &["a"]);
    create!(Library::factory() { slug: "/acme/a", state: app::models::LibraryState::Disallowed }).await?;

    app.command(&list.command("--retry-failed"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: skipped (withdrawn)");

    app.assert_database_count("jobs", 0).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_taken_down_repository_is_never_added(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("takedown", &["a"]);
    take_down("https://github.com/acme/a").await?;

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: skipped (withdrawn)");

    assert_eq!(slugs().await?, Vec::<String>::new());
    Ok(())
}

#[laravel::test(app = capped)]
async fn a_cap_filled_during_a_wait_stops_the_run(app: Application) -> laravel::Result<()> {
    let _http = github();
    swap(&app, Some(Meanwhile::AddsALibrary));
    let list = List::new("filled", &["a", "b"]);

    app.command(&list.command("--reserve 8 --max-inflight 1"))
        .await
        .assert_successful()
        .assert_output_contains("waiting for 1 runs (0 min)")
        .assert_output_contains("stopped at the cap: 1 added, 1 waiting");

    assert_eq!(slugs().await?, ["/acme/a", "/other/lib"]);
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_takedown_during_a_wait_is_honoured(app: Application) -> laravel::Result<()> {
    let _http = github();
    swap(&app, Some(Meanwhile::TakesDown("https://github.com/acme/b")));
    let list = List::new("meanwhile", &["a", "b"]);

    app.command(&list.command("--max-inflight 1"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/b: skipped (withdrawn)");

    assert_eq!(slugs().await?, acme(&["a"]));
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_takedown_during_a_wait_stops_a_retry(app: Application) -> laravel::Result<()> {
    let _http = github();
    swap(&app, Some(Meanwhile::TakesDown("https://github.com/acme/b")));
    let list = List::new("meanwhile-retry", &["a", "b"]);
    unqueued("acme/a").await?;
    unqueued("acme/b").await?;
    let mut version = version_of("/acme/b").await?;
    update!(version {
        state: VersionState::Error
    })
    .await?;

    app.command(&list.command("--retry-failed --max-inflight 1"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/b: skipped (withdrawn)");

    app.assert_database_count("jobs", 1).await;
    assert_eq!(version_of("/acme/b").await?.state, VersionState::Error);
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_licence_not_indexed_is_failed_with_the_reason(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("licence", &["unlicensed", "gone", "archived", "private"]);

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("/acme/unlicensed: failed: licence none is not an OSI-approved licence we index")
        .assert_output_contains("/acme/gone: failed: repository not found")
        .assert_output_contains("/acme/archived: failed: repository is archived")
        .assert_output_contains("/acme/private: failed: repository is not public")
        .assert_output_contains("0 added, 4 failed, 0 deferred");

    assert_eq!(slugs().await?, Vec::<String>::new());
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_list_file_is_not_held_to_the_star_floor(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("floor", &["a"]);
    let text = std::fs::read_to_string(&list.0)?.replace("2000", "120");
    std::fs::write(&list.0, text)?;

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("1 added, 0 failed, 0 deferred");

    assert_eq!(slugs().await?, acme(&["a"]));
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_github_rate_limit_defers_rather_than_fails(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("limit", &["limited", "b"]);

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("/acme/limited: deferred:")
        .assert_output_contains("1 added, 0 failed, 1 deferred");

    assert_eq!(slugs().await?, acme(&["b"]));
    Ok(())
}

#[laravel::test(app = seeding)]
async fn the_queue_never_holds_more_than_max_inflight(app: Application) -> laravel::Result<()> {
    let _http = github();
    let worker = worker(&app);
    let list = List::new("inflight", &SIX);
    // Another's run in flight is not the seeder's to wait for.
    let other = create!(Library::factory() { slug: "/other/lib" }).await?;
    create!(LibraryVersion::factory() { library: &other, state: VersionState::Indexing, id: 1_000_000 }).await?;

    app.command(&list.command("")).await.assert_successful();

    // Before each of the last four registrations: two of the seeder's (the default) and the other's.
    assert_eq!(*worker.seen.lock().unwrap(), [3; 4]);
    Ok(())
}

#[laravel::test(app = seeding)]
async fn at_the_time_limit_it_adds_no_more_and_a_rerun_goes_on(app: Application) -> laravel::Result<()> {
    let _http = github();
    timed(&app, false);
    let list = List::new("time", &SIX);
    let command = list.command("--max-inflight 1 --max-minutes 1");

    app.command(&command)
        .await
        .assert_successful()
        .assert_output_contains("stopped at the time limit: 4 added, 2 waiting; run it again to go on");
    assert_eq!(slugs().await?, acme(&SIX[..4]));

    app.command(&command)
        .await
        .assert_successful()
        .assert_output_contains("2 added, 0 failed, 0 deferred");
    assert_eq!(slugs().await?, acme(&SIX));
    app.assert_database_count("jobs", 6).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_stop_waits_three_minutes_more_and_leaves_the_runs_queued_once(app: Application) -> laravel::Result<()> {
    let _http = github();
    let stuck = timed(&app, true);
    let list = List::new("stuck", &SIX);

    let run = app.command(&list.command("--max-inflight 2 --max-minutes 1")).await;
    run.assert_successful()
        .assert_output_contains("stopped at the time limit: 2 added, 4 waiting");
    // A line each minute of the waiting, so a console that ends silent commands stays.
    for minute in 0..4 {
        run.assert_output_contains(&format!("waiting for 2 runs ({minute} min)"));
    }
    // Four minutes of waits: the limit and the three more.
    assert_eq!(stuck.seen.lock().unwrap().len(), 16);
    assert_eq!(in_flight().await.len(), 2);
    app.assert_database_count("jobs", 2).await;

    timed(&app, false);
    app.command(&list.command("--max-minutes 0"))
        .await
        .assert_successful()
        .assert_output_contains("4 added");
    assert_eq!(slugs().await?, acme(&SIX));
    app.assert_database_count("jobs", 6).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn no_minutes_means_no_time_limit(app: Application) -> laravel::Result<()> {
    let _http = github();
    let worker = timed(&app, false);
    let list = List::new("unlimited", &EIGHT);

    app.command(&list.command("--max-inflight 1 --max-minutes 0"))
        .await
        .assert_successful()
        .assert_output_contains("8 added");

    assert_eq!(worker.seen.lock().unwrap().len(), 7);
    Ok(())
}

#[laravel::test(app = seeding)]
async fn a_database_at_the_size_limit_takes_nothing(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("size", &["a", "b"]);

    app.command(&list.command("--max-db-bytes 1000"))
        .await
        .assert_successful()
        .assert_output_contains("stopped at the size limit: ")
        .assert_output_contains(" of 1000 bytes")
        .assert_output_contains("0 added");

    assert_eq!(slugs().await?, Vec::<String>::new());
    app.assert_database_count("jobs", 0).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn failed_runs_are_listed_and_retried_only_on_request(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("retry", &["a"]);
    unqueued("acme/a").await?;
    let mut version = version_of("/acme/a").await?;
    update!(version {
        state: VersionState::Error,
        error: Some("no documentation files found".to_owned())
    })
    .await?;

    app.command(&list.command(""))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: failed: no documentation files found");
    app.assert_database_count("jobs", 0).await;

    app.command(&list.command("--retry-failed"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: queued again");
    app.assert_database_count("jobs", 1).await;
    assert_eq!(version_of("/acme/a").await?.state, VersionState::Queued);

    // A lookup's library is not the seeder's to run again.
    let mut library = Library::query().first_or_fail().await?;
    update!(library {
        origin: LibraryOrigin::OnDemand
    })
    .await?;
    let mut version = version_of("/acme/a").await?;
    update!(version {
        state: VersionState::Error
    })
    .await?;
    app.command(&list.command("--retry-failed"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: failed: no documentation files found");
    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test(app = seeding)]
async fn report_lists_thin_libraries(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("report", &["a", "b", "c", "d", "e"]);
    app.command(&list.command("--limit 4")).await.assert_successful();
    for (slug, snippets, fallback) in [("/acme/a", 40, false), ("/acme/b", 9, false), ("/acme/c", 40, true)] {
        let mut version = version_of(slug).await?;
        update!(version {
            state: VersionState::Finalized,
            generation: 1,
            total_snippets: snippets,
            fallback
        })
        .await?;
    }
    let version = version_of("/acme/b").await?;
    create!(IndexRun {
        library_version_id: version.id,
        stage: "finalized",
        stats: Some(json!({ "skipped_formats": { "adoc": 228 } })),
        started_at: laravel::now(),
    })
    .await?;
    let mut version = version_of("/acme/d").await?;
    update!(version {
        state: VersionState::Error,
        error: Some("boom".to_owned())
    })
    .await?;

    app.command(&list.command("--report"))
        .await
        .assert_successful()
        .assert_output_contains("/acme/a: served, 40 snippets\n")
        .assert_output_contains("/acme/b: served, 9 snippets\n")
        .assert_output_contains("/acme/c: served, 40 snippets, fallback\n")
        .assert_output_contains("/acme/d: failed: boom")
        .assert_output_contains("/acme/e: waiting")
        .assert_output_contains("3 served, 0 indexing, 0 queued, 1 failed, 1 waiting, 0 withdrawn")
        .assert_output_contains("why an entry was not added is not stored")
        .assert_output_contains("Failed:\n  /acme/d: boom\n")
        .assert_output_contains(
            "Thin:\n  /acme/b (9 snippets), thin: 228 .adoc files not read\n  /acme/c (40 snippets, fallback)\n",
        );
    Ok(())
}

#[laravel::test(app = seeding)]
async fn sample_spreads_evenly(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let list = List::new("sample", &EIGHT);

    app.command(&list.command("--sample 4")).await.assert_successful();

    assert_eq!(slugs().await?, acme(&["a", "c", "e", "g"]));
    // Without `--file`, the committed list.
    app.command("library:seed --report --sample 1")
        .await
        .assert_successful()
        .assert_output_contains("1 waiting");
    Ok(())
}

/// Taking every second entry of an interleaved list would take one registry's only.
#[laravel::test(app = seeding)]
async fn sample_takes_each_registrys_share(app: Application) -> laravel::Result<()> {
    let _http = github();
    worker(&app);
    let names = EIGHT.iter().zip(["npm", "pypi"].into_iter().cycle());
    let list = List::of(
        "shares",
        &names.map(|(name, registry)| (*name, registry)).collect::<Vec<_>>(),
    );

    app.command(&list.command("--sample 4")).await.assert_successful();

    assert_eq!(slugs().await?, acme(&["a", "b", "e", "f"]));
    Ok(())
}

/// GitHub as the list recorded it, but for what the repository's name says has changed since.
fn upstream() -> HttpFake {
    let repo = |full_name: &str| {
        let name = full_name.rsplit('/').next().unwrap_or_default();
        let spdx = if name == "relicensed" { "GPL-3.0" } else { "MIT" };
        let body = json!({
            "full_name": full_name,
            "license": { "spdx_id": spdx },
            "stargazers_count": if name == "faded" { 999 } else { 2000 },
            "archived": name == "archived",
            "private": name == "private",
        });
        client::response()
            .header("content-type", "application/json")
            .header("x-ratelimit-resource", "core")
            .header("x-ratelimit-remaining", "4000")
            .body(body.to_string())
    };
    client::fake()
        .with("api.github.com/repositories/7", move |_: &Request| repo("Acme/Fresh"))
        .with("api.github.com/repos/*", move |request: &Request| {
            match request.url().rsplit('/').next().unwrap_or_default() {
                "old" => client::response()
                    .status(301)
                    .header("location", "https://api.github.com/repositories/7"),
                "gone" => client::response().status(404),
                "limited" => client::response().status(403),
                name => repo(&format!("Acme/{name}")),
            }
        })
}

impl List {
    /// `seed:check` on this list.
    fn check(&self) -> String {
        format!("seed:check --file {}", self.0.display())
    }
}

#[laravel::test(app = seeding)]
async fn check_passes_a_list_that_still_holds(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-ok", &["a", "b"]);

    app.command(&list.check())
        .await
        .assert_successful()
        .assert_output_contains("2 entries, 0 stale.");
    Ok(())
}

#[laravel::test(app = seeding)]
async fn check_finds_a_renamed_repository(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-renamed", &["old", "b"]);

    app.command(&list.check())
        .await
        .assert_failed()
        .assert_output_contains("acme/old")
        .assert_output_contains("renamed to acme/fresh")
        .assert_output_contains("2 entries, 1 stale.");
    Ok(())
}

#[laravel::test(app = seeding)]
async fn check_finds_a_changed_licence(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-licence", &["relicensed"]);

    app.command(&list.check())
        .await
        .assert_failed()
        .assert_output_contains("licence MIT is now GPL-3.0");
    Ok(())
}

#[laravel::test(app = seeding)]
async fn check_finds_an_archived_repository(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-archived", &["archived", "gone", "private", "faded"]);

    app.command(&list.check())
        .await
        .assert_failed()
        .assert_output_contains("archived")
        .assert_output_contains("not found")
        .assert_output_contains("not public")
        .assert_output_contains("999 stars")
        .assert_output_contains("4 entries, 4 stale.");
    Ok(())
}

#[laravel::test(app = seeding)]
async fn check_does_not_pass_what_it_could_not_ask(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-limited", &["limited", "b"]);

    app.command(&list.check())
        .await
        .assert_failed()
        .assert_output_contains("not checked")
        .assert_output_contains("2 entries, 0 stale, 1 not checked.");
    Ok(())
}

fn database_cache() -> Application {
    app_with(&[("CACHE_STORE", "database")])
}

#[laravel::test(app = database_cache)]
async fn check_writes_nothing(app: Application) -> laravel::Result<()> {
    let _http = upstream();
    let list = List::new("check-writes", &["a", "old", "gone"]);

    app.command(&list.check()).await.assert_failed();

    app.assert_database_count("libraries", 0).await;
    app.assert_database_count("jobs", 0).await;
    app.assert_database_count("cache", 0).await;
    Ok(())
}

fn without_token() -> Application {
    app_with(&[("GITHUB_TOKEN", "")])
}

#[laravel::test(app = without_token)]
async fn check_needs_a_token(app: Application) -> laravel::Result<()> {
    let http = upstream();
    let list = List::new("check-token", &["a"]);

    app.command(&list.check())
        .await
        .assert_failed()
        .assert_error_output_contains("set GITHUB_TOKEN");
    http.assert_nothing_sent();
    Ok(())
}

/// A stop during `--retry-failed` counts the failed runs it did not reach and says how to go on.
#[laravel::test(app = seeding)]
async fn a_stop_counts_the_failed_runs_still_to_retry(app: Application) -> laravel::Result<()> {
    let _http = github();
    timed(&app, false);
    let list = List::new("retry-stop", &SIX);
    for name in SIX {
        unqueued(&format!("acme/{name}")).await?;
        let mut version = version_of(&format!("/acme/{name}")).await?;
        update!(version {
            state: VersionState::Error
        })
        .await?;
    }

    app.command(&list.command("--retry-failed --max-db-bytes 1000"))
        .await
        .assert_successful()
        .assert_output_contains(" of 1000 bytes; 6 failed runs still to retry, run it again with --retry-failed");

    let run = app
        .command(&list.command("--retry-failed --max-inflight 1 --max-minutes 1"))
        .await;
    run.assert_successful().assert_output_contains(
        "stopped at the time limit: 0 added, 2 failed runs still to retry, run it again with --retry-failed",
    );
    Ok(())
}
