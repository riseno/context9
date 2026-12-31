mod support;

use std::time::Duration;

use app::config::refresh::Refresh;
use app::ingest::refresh::{self, Checked, Tier};
use app::ingest::{pipeline, register, versions};
use app::models::{
    IndexRun, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Snippet, VersionSource, VersionState,
};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::{self, IndexLibraryVersion};
use laravel::db;
use laravel::http::client::{self, FakeResponse, HttpFake};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::{Dates, Timestamp, ToSpan};
use laravel::workflow;
use support::git::Repo;
use support::{database_queue, fake_embeddings, reload, seed_demo};

const HOUR: Duration = Duration::from_secs(3600);

fn batch_of_two() -> Application {
    app::testing::configure().with_env("REFRESH_BATCH", "2").create()
}

fn no_time() -> Application {
    app::testing::configure().with_env("REFRESH_MAX_SECONDS", "0").create()
}

fn repo() -> Repo {
    Repo::new(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide explains how routes reach their handlers.\n",
    )])
}

async fn indexed(app: &Application, repo: &Repo) -> laravel::Result<(Library, LibraryVersion)> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    app.workflow(IndexLibraryVersion::new(registered.version.id))
        .await
        .assert_completed();
    let version = LibraryVersion::find_or_fail(registered.version.id).await?;
    Ok((Library::find_or_fail(version.library_id).await?, version))
}

async fn ask(slug: &str, version: Option<&str>) -> laravel::Result<ContextOutcome> {
    let request = ContextRequest {
        library_id: slug.parse().expect("id"),
        query: "routes handlers".to_owned(),
        language: None,
        version: version.map(str::to_owned),
    };
    retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await
}

#[laravel::test]
fn tier_thresholds(_app: Application) {
    let config = Refresh::current();
    assert_eq!(refresh::tier(99, &config), Tier::Warm);
    assert_eq!(refresh::tier(100, &config), Tier::Hot);
    assert_eq!(refresh::tier(9, &config), Tier::Cold);
    assert_eq!(refresh::tier(10, &config), Tier::Warm);
}

#[laravel::test]
fn interval_table(_app: Application) {
    let config = Refresh::current();
    let interval = |tier, is_default, kind, failures| refresh::interval(tier, is_default, kind, failures, &config);
    assert_eq!(interval(Tier::Hot, true, LibraryKind::Git, 0), 6 * HOUR);
    assert_eq!(interval(Tier::Warm, true, LibraryKind::Git, 0), 24 * HOUR);
    assert_eq!(interval(Tier::Cold, true, LibraryKind::Git, 0), 168 * HOUR);
    assert_eq!(
        interval(Tier::Hot, false, LibraryKind::Git, 0),
        168 * HOUR,
        "a tag version"
    );
    assert_eq!(interval(Tier::Hot, true, LibraryKind::Website, 0), 168 * HOUR);
    assert_eq!(interval(Tier::Hot, true, LibraryKind::Git, 3), 48 * HOUR);
    assert_eq!(interval(Tier::Hot, true, LibraryKind::Git, 10), 192 * HOUR);
}

#[laravel::test]
fn is_due_table(_app: Application) {
    let now = laravel::now().timestamp();
    let ago = |seconds: i64| now.checked_sub(seconds.seconds()).unwrap();
    assert!(refresh::is_due(None, now, HOUR));
    assert!(refresh::is_due(Some(ago(3600)), now, HOUR));
    assert!(!refresh::is_due(Some(ago(3599)), now, HOUR));
}

async fn query_counts() -> laravel::Result<Vec<(String, i64)>> {
    let rows = db::query!(
        "SELECT l.slug, q.queries FROM query_stats q JOIN libraries l ON l.id = q.library_id ORDER BY q.day, l.slug"
    )
    .select()
    .await?;
    rows.iter()
        .map(|row| Ok((row.try_get("slug")?, row.try_get("queries")?)))
        .collect()
}

#[laravel::test]
async fn a_served_query_is_counted_once_per_day(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    seed_demo().await?;
    create!(Library::factory() {
        slug: "/acme/old",
        state: LibraryState::Redirect,
        redirect_to: "/acme/demo",
    })
    .await?;

    ask("/acme/demo", None).await?;
    ask("/acme/old", None).await?;
    assert_eq!(ask("/acme/missing", None).await?, ContextOutcome::NotFound);
    app.travel(1.days());
    ask("/acme/demo", None).await?;

    assert_eq!(
        query_counts().await?,
        [("/acme/demo".to_owned(), 2), ("/acme/demo".to_owned(), 1)]
    );
    Ok(())
}

#[laravel::test]
async fn unchanged_sha_starts_nothing_and_updates_checked_at(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (library, version) = indexed(&app, &repo).await?;
    let workflows = workflow::fake();

    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Unchanged);

    workflows.assert_nothing_started();
    let version = reload(&version).await?;
    assert!(version.checked_at.is_some());
    assert_eq!(version.check_failures, 0);
    Ok(())
}

#[laravel::test]
async fn a_new_commit_starts_one_run_and_indexes_it(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (library, version) = indexed(&app, &repo).await?;
    let head = repo.advance(&[(
        "docs/guide.md",
        "# Guide\n\nThe guide now explains how middleware wraps the handlers.\n",
    )]);

    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Started);

    let version = reload(&version).await?;
    assert_eq!(version.commit_sha, Some(head));
    assert_eq!(version.generation, 2);
    let ContextOutcome::Found(answer) = ask("/acme/demo", None).await? else {
        panic!("not found");
    };
    assert!(answer.snippets[0].content.contains("middleware"));
    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Unchanged);
    Ok(())
}

#[laravel::test(app = database_queue)]
async fn checking_twice_before_the_run_starts_one_run(app: Application) -> laravel::Result<()> {
    let repo = repo();
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    let mut version = registered.version;
    update!(version {
        generation: 1,
        state: VersionState::Finalized,
        commit_sha: "0000000000000000000000000000000000000000",
    })
    .await?;

    assert_eq!(
        refresh::check(&version, &registered.library, false).await?,
        Checked::Started
    );
    assert_eq!(
        refresh::check(&version, &registered.library, false).await?,
        Checked::Running
    );

    app.assert_database_count("jobs", 1).await;
    Ok(())
}

#[laravel::test]
async fn tag_and_branch_versions_use_their_own_ref(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.branch(
        "release",
        &[(
            "docs/guide.md",
            "# Guide\n\nThe release guide explains routes and handlers.\n",
        )],
    );
    repo.annotated_tag("v2");
    let (library, _) = indexed(&app, &repo).await?;
    let release = versions::add(&library, "release", VersionSource::Operator)
        .await
        .expect("release");
    let tag = versions::add(&library, "v2", VersionSource::Operator)
        .await
        .expect("v2");
    for version in [&release, &tag] {
        app.workflow(IndexLibraryVersion::new(version.id))
            .await
            .assert_completed();
    }
    let (release, tag) = (reload(&release).await?, reload(&tag).await?);
    let workflows = workflow::fake();

    assert_eq!(
        refresh::check(&tag, &library, false).await?,
        Checked::Unchanged,
        "peeled tag"
    );
    assert_eq!(refresh::check(&release, &library, false).await?, Checked::Unchanged);
    let work = repo.path.parent().unwrap().join("work");
    let git = |args: &[&str]| {
        let status = support::isolated::command("git")
            .args(args)
            .current_dir(&work)
            .status()
            .unwrap();
        assert!(status.success(), "{args:?}");
    };
    git(&["checkout", "-q", "release"]);
    std::fs::write(
        work.join("docs/extra.md"),
        "# Extra\n\nExtra notes about routes and their handlers.\n",
    )?;
    git(&["add", "-A"]);
    git(&[
        "-c",
        "user.name=T",
        "-c",
        "user.email=t@e",
        "commit",
        "-q",
        "-m",
        "move",
    ]);
    git(&["push", "-q", &repo.path.to_string_lossy(), "release"]);
    git(&["checkout", "-q", "main"]);

    assert_eq!(refresh::check(&release, &library, false).await?, Checked::Started);
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == release.id);
    Ok(())
}

#[laravel::test]
async fn ls_remote_failure_backs_off(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (mut library, version) = indexed(&app, &repo).await?;
    let served = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .count()
        .await?;
    update!(library {
        repo_url: format!("{}-gone", repo.url())
    })
    .await?;

    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Failed);

    let failed = reload(&version).await?;
    assert_eq!(failed.check_failures, 1);
    assert_eq!(failed.generation, 1);
    assert_eq!(
        Snippet::query()
            .filter(Snippet::library_version_id.eq(version.id))
            .count()
            .await?,
        served
    );
    let config = Refresh::current();
    let interval = refresh::interval(Tier::Cold, true, LibraryKind::Git, failed.check_failures, &config);
    assert_eq!(interval, 2 * 168 * HOUR);
    let checked_at = failed.checked_at.expect("checked");
    let at = |hours: i64| checked_at.checked_add(hours.hours()).unwrap();
    assert!(!refresh::is_due(Some(checked_at), at(168), interval));
    assert!(refresh::is_due(Some(checked_at), at(2 * 168), interval));

    update!(library { repo_url: repo.url() }).await?;
    assert_eq!(refresh::check(&failed, &library, false).await?, Checked::Unchanged);
    assert_eq!(reload(&version).await?.check_failures, 0);
    Ok(())
}

/// A git library whose default version serves generation 1 of `repo` at its current commit.
async fn served_row(
    repo: &Repo,
    slug: &str,
    state: LibraryState,
    version_state: VersionState,
) -> laravel::Result<LibraryVersion> {
    let library = create!(Library::factory() {
        slug,
        kind: LibraryKind::Git,
        state,
        repo_url: repo.url(),
    })
    .await?;
    create!(LibraryVersion::factory() {
        library: &library,
        state: version_state,
        generation: 1,
        commit_sha: repo.head(),
    })
    .await
}

async fn was_checked(version: &LibraryVersion) -> laravel::Result<bool> {
    Ok(reload(version).await?.checked_at.is_some())
}

#[laravel::test]
async fn disallowed_and_redirected_libraries_are_not_checked(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let disallowed = served_row(&repo, "/acme/a", LibraryState::Disallowed, VersionState::Finalized).await?;
    let moved = served_row(&repo, "/acme/b", LibraryState::Redirect, VersionState::Finalized).await?;

    let summary = refresh::run_due().await?;

    assert_eq!(summary.checked, 0);
    assert!(!was_checked(&disallowed).await? && !was_checked(&moved).await?);
    Ok(())
}

#[laravel::test]
async fn a_version_in_error_with_a_served_generation_is_retried(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let mut errored = served_row(&repo, "/acme/a", LibraryState::Active, VersionState::Error).await?;
    update!(errored {
        commit_sha: "0000000000000000000000000000000000000000"
    })
    .await?;
    let workflows = workflow::fake();

    let summary = refresh::run_due().await?;

    assert_eq!((summary.checked, summary.started, summary.failed), (1, 1, 0));
    workflows.assert_started_where::<IndexLibraryVersion>(|run| run.library_version_id == errored.id);
    Ok(())
}

#[laravel::test]
async fn a_failed_first_run_is_retried_with_backoff(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    let (library, _) = indexed(&app, &repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    // As the workflow leaves a first run that failed, such as on an embeddings outage.
    pipeline::fail(v1.id, "embeddings server unreachable").await?;
    let workflows = workflow::fake();
    let retries = || {
        workflows
            .started::<IndexLibraryVersion>()
            .iter()
            .filter(|run| run.library_version_id == v1.id)
            .count()
    };

    refresh::run_due().await?;
    assert_eq!(retries(), 1, "retried at the next tick");

    pipeline::fail(v1.id, "embeddings server unreachable").await?;
    app.travel(23.hours());
    refresh::run_due().await?;
    assert_eq!(retries(), 1, "after two failures, 24 hours on the hot schedule");
    app.travel(1.hours());
    refresh::run_due().await?;
    assert_eq!(retries(), 2);
    Ok(())
}

#[laravel::test]
async fn a_queued_version_is_left_to_its_run(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let mut version = served_row(&repo, "/acme/a", LibraryState::Active, VersionState::Queued).await?;
    update!(version { generation: 0 }).await?;

    assert_eq!(refresh::run_due().await?.checked, 0);
    assert!(!was_checked(&version).await?);
    Ok(())
}

#[laravel::test]
async fn failing_runs_back_off(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (library, version) = indexed(&app, &repo).await?;
    // Every run of the next commit fails: it has no documentation.
    repo.advance(&[("docs/guide.md", ""), ("src/lib.rs", "fn main() {}\n")]);

    let mut failures = Vec::new();
    for _ in 0..3 {
        let checked = refresh::check(&reload(&version).await?, &library, false).await?;
        assert_eq!(checked, Checked::Started);
        failures.push(reload(&version).await?.check_failures);
    }

    assert_eq!(failures, [1, 2, 3]);
    Ok(())
}

#[laravel::test]
async fn a_version_deleted_during_the_tick_does_not_end_it(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let configured = Repo::new(&[
        (
            "docs/guide.md",
            "# Guide\n\nThe guide explains how routes reach their handlers.\n",
        ),
        ("context9.json", r#"{"previousVersions":[{"tag":"v1"}]}"#),
    ]);
    configured.tag("v1");
    let (library, _) = indexed(&app, &configured).await?;
    let other_repo = repo();
    let other = served_row(
        &other_repo,
        "/acme/other",
        LibraryState::Active,
        VersionState::Finalized,
    )
    .await?;
    // The run the tick starts for `latest` deletes v1, whose row the tick has already read.
    configured.advance(&[("context9.json", "{}")]);

    refresh::run_due().await?;

    let v1 = LibraryVersion::first_where(LibraryVersion::library_id.eq(library.id) & LibraryVersion::label.eq("v1"));
    assert!(v1.await?.is_none());
    assert!(was_checked(&other).await?, "the rows after it are still checked");
    Ok(())
}

async fn five_due(repo: &Repo) -> laravel::Result<Vec<LibraryVersion>> {
    let long_ago: Timestamp = laravel::now().minus(30.days()).timestamp();
    let mut versions = Vec::new();
    for index in 0..5 {
        let mut version = served_row(
            repo,
            &format!("/acme/lib{index}"),
            LibraryState::Active,
            VersionState::Finalized,
        )
        .await?;
        update!(version { checked_at: long_ago }).await?;
        versions.push(version);
    }
    Ok(versions)
}

#[laravel::test(app = batch_of_two)]
async fn run_due_respects_the_batch(app: Application) -> laravel::Result<()> {
    let repo = repo();
    five_due(&repo).await?;
    app.travel(1.minutes());

    let summary = refresh::run_due().await?;

    assert_eq!(summary.checked, 2);
    Ok(())
}

fn batch_of_one() -> Application {
    app::testing::configure().with_env("REFRESH_BATCH", "1").create()
}

#[laravel::test(app = batch_of_one)]
async fn a_due_hot_library_is_not_starved_by_cold_ones_checked_earlier(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    let at = |hours: i64| -> Timestamp { laravel::now().minus(hours.hours()).timestamp() };
    for index in 0..4 {
        let mut cold = served_row(
            &repo,
            &format!("/acme/cold{index}"),
            LibraryState::Active,
            VersionState::Finalized,
        )
        .await?;
        update!(cold { checked_at: at(8) }).await?;
    }
    let mut hot = served_row(&repo, "/acme/hot", LibraryState::Active, VersionState::Finalized).await?;
    update!(hot { checked_at: at(7) }).await?;
    let library_id = hot.library_id;
    let day = laravel::time::today();
    db::query!("INSERT INTO query_stats (library_id, day, queries) VALUES ({library_id}, {day}, 100)")
        .insert()
        .await?;

    let summary = refresh::run_due().await?;

    assert_eq!(summary.checked, 1);
    assert!(
        reload(&hot).await?.checked_at > Some(at(1)),
        "the hot library was the one checked"
    );
    Ok(())
}

#[laravel::test(app = no_time)]
async fn run_due_stops_at_the_deadline(_app: Application) -> laravel::Result<()> {
    let repo = repo();
    five_due(&repo).await?;

    assert_eq!(refresh::run_due().await?.checked, 1);
    Ok(())
}

const LLMS: &str =
    "# Docs Test\n\n> Docs Test is a library for testing refresh.\n\n## Docs\n\n- [A](/a.md): the first page\n";
const A: &str = "# Alpha\n\nAlpha pages explain how a refresh finds the content unchanged.\n";

fn markdown(body: &str) -> FakeResponse {
    client::response()
        .header("content-type", "text/markdown; charset=utf-8")
        .body(body.to_owned())
}

fn site(page: &str) -> HttpFake {
    fake_embeddings()
        .with("docs.test/llms.txt", markdown(LLMS))
        .with("docs.test/a.md", markdown(page))
}

#[laravel::test]
async fn non_git_source_with_the_same_digest_ends_without_a_new_generation(app: Application) -> laravel::Result<()> {
    let library = create!(Library {
        slug: "/llmstxt/docs.test",
        kind: LibraryKind::Llmstxt,
        title: "llms",
        description: "",
        repo_url: "https://docs.test/llms.txt",
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true,
    })
    .await?;
    {
        let _http = site(A);
        app.workflow(IndexLibraryVersion::new(version.id))
            .await
            .assert_completed();
    }
    let rows = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    let indexed_at = reload(&version).await?.indexed_at;
    app.travel(1.hours());

    let http = site(A);
    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Started);

    http.assert_not_sent(|request| request.url().contains("/embeddings"));
    let unchanged = reload(&version).await?;
    assert_eq!((unchanged.generation, unchanged.state), (1, VersionState::Finalized));
    assert_eq!(unchanged.indexed_at, indexed_at, "the content is as old as it was");
    assert!(unchanged.checked_at > indexed_at);
    let after = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    assert_eq!(
        after.iter().map(|row| row.id).collect::<Vec<_>>(),
        rows.iter().map(|row| row.id).collect::<Vec<_>>(),
        "no rows deleted or added"
    );
    let run = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version.id))
        .order_by(IndexRun::id.desc())
        .first_or_fail()
        .await?;
    assert_eq!(
        (run.stage.as_str(), run.stats.expect("stats")["unchanged"].clone()),
        ("finalized", json!(true))
    );
    drop(http);

    let _http = site("# Alpha\n\nAlpha pages now explain how a changed page swaps the generation.\n");
    assert_eq!(refresh::check(&version, &library, false).await?, Checked::Started);
    assert_eq!(reload(&version).await?.generation, 2);
    Ok(())
}

#[laravel::test]
async fn an_unchanged_run_leaves_a_version_made_due_still_due(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (_, version) = indexed(&app, &repo).await?;
    // A release that arrived while the run was live.
    db::query!("UPDATE library_versions SET checked_at = NULL WHERE id = {version.id}")
        .update()
        .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let after = reload(&version).await?;
    assert_eq!((after.generation, after.checked_at), (1, None));
    Ok(())
}

#[laravel::test]
async fn reindex_forces_a_run_on_an_unchanged_repo(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    let (_, version) = indexed(&app, &repo).await?;

    app.command("library:reindex acme/demo --sync")
        .await
        .assert_successful();

    assert_eq!(reload(&version).await?.generation, 2);
    Ok(())
}

#[laravel::test]
async fn library_refresh_checks_every_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = repo();
    repo.tag("v1");
    let (library, latest) = indexed(&app, &repo).await?;
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");
    app.workflow(IndexLibraryVersion::new(v1.id)).await.assert_completed();

    app.command("library:refresh acme/demo")
        .await
        .assert_successful()
        .assert_error_output_contains("Checked 2 versions: 0 started, 0 failed.");

    assert!(was_checked(&latest).await? && was_checked(&v1).await?);
    Ok(())
}

#[laravel::test]
async fn schedule_registers_refresh_due(app: Application) {
    app.command("schedule:list")
        .await
        .assert_successful()
        .assert_output_contains("refresh-due")
        .assert_output_contains("*/15 * * * *");
}

/// `workflow:recover` runs only once both index queues are idle, as it gives a run whose
/// wake-up is still queued a second advance (the framework's recover wakes every overdue run, and
/// has no per-queue option). When this second advance is gone after an upgrade, the gate can go.
#[laravel::test(app = database_queue)]
async fn recover_waits_for_idle_queues_as_it_doubles_a_queued_wake_up(app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
    let version = create!(LibraryVersion::factory() { library: &library, state: VersionState::Queued }).await?;
    IndexLibraryVersion::new(version.id)
        .start_once(LibraryOrigin::OnDemand)
        .await?;
    app.travel(10.minutes());
    assert!(!workflows::indexing_queue_idle().await?, "the gate holds recover back");

    app.command("workflow:recover").await.assert_successful();

    app.assert_database_count("jobs", 2).await;
    Ok(())
}
