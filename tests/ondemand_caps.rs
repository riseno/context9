//! A lookup's run is bounded by the on-demand caps, queued apart from the operator's runs, and
//! reported as stopped only once nothing moves.

mod support;

use app::ingest::{embedding, host, pipeline, refresh};
use app::models::{
    Document, IndexRun, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, VersionState,
};
use app::ondemand::status::{self, Status};
use app::ondemand::{self, Lookup};
use app::workflows::{IndexLibraryVersion, ONDEMAND_QUEUE};
use laravel::http::client;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel::{db, queue, workflow};
use serde_json::json;
use support::git::Repo;
use support::{MIT, fake_embeddings};

/// `count` sections of prose in one Markdown file, one snippet each.
fn sections(count: usize) -> String {
    (0..count)
        .map(|i| format!("## Topic {i}\n\nWidget topic {i} explains one more part of the widget API.\n\n"))
        .collect()
}

async fn library(repo: &Repo, slug: &str, origin: LibraryOrigin) -> laravel::Result<(Library, LibraryVersion)> {
    let library = create!(Library {
        slug,
        title: "widget",
        description: "",
        repo_url: repo.url(),
        origin,
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true,
    })
    .await?;
    Ok((library, version))
}

/// Review Focus 2: one lookup must not buy a 100k-snippet run.
#[laravel::test]
async fn an_on_demand_run_stops_at_its_snippet_cap(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", &sections(6000)), ("LICENSE", MIT)]);
    let (library, version) = library(&repo, "/acme/widget", LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!((version.generation, version.state), (0, VersionState::Error));
    let error = version.error.clone().unwrap_or_default();
    assert!(error.contains("over the limit of 5000 snippets"), "{error}");
    assert_eq!(
        Library::find_or_fail(library.id).await?.state,
        LibraryState::Disallowed,
        "withdrawn, so no lookup starts it again"
    );
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Rejected {
            reason: status::reason(Some(&error))
        })
    );
    let documents = Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .count()
        .await?;
    assert_eq!(documents, 0, "nothing staged is left");
    let run = IndexRun::first_where(IndexRun::library_version_id.eq(version.id))
        .await?
        .expect("a run");
    assert_eq!(run.stage, "failed");
    http.assert_not_sent(|request| request.url().ends_with("/embeddings"));
    Ok(())
}

fn small_on_demand_caps() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_MAX_SNIPPETS", "3")
        .with_env("ONDEMAND_MAX_FILES", "2")
        .with_env("ONDEMAND_MAX_BYTES", "2000")
        .create()
}

#[laravel::test(app = small_on_demand_caps)]
async fn an_on_demand_run_ignores_the_operator_caps_being_larger(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let one = |text: &str| format!("# One\n\n{text}\n");
    // The files and bytes caps select instead (`a_repository_past_the_files_cap_keeps_the_best_files`);
    // a file over the bytes cap alone leaves nothing to index.
    let cases = [
        ("over the limit of 3 snippets", sections(4)),
        ("no documentation", one(&"Widgets render forms. ".repeat(100))),
    ];
    for (index, (expected, guide)) in cases.into_iter().enumerate() {
        let repo = Repo::new(&[("docs/guide.md", &guide), ("LICENSE", MIT)]);

        let (_, on_demand) = library(&repo, &format!("/acme/widget-{index}"), LibraryOrigin::OnDemand).await?;
        app.workflow(IndexLibraryVersion::new(on_demand.id))
            .await
            .assert_failed();
        let error = LibraryVersion::find_or_fail(on_demand.id)
            .await?
            .error
            .unwrap_or_default();
        assert!(error.contains(expected), "{expected}: {error}");

        let (_, operator) = library(&repo, &format!("/acme/operator-{index}"), LibraryOrigin::Operator).await?;
        app.workflow(IndexLibraryVersion::new(operator.id))
            .await
            .assert_completed();
    }
    Ok(())
}

fn small_operator_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_LIBRARY_SNIPPETS", "2")
        .create()
}

#[laravel::test(app = small_operator_cap)]
async fn the_operator_cap_holds_when_it_is_the_smaller(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", &sections(3)), ("LICENSE", MIT)]);
    let (_, version) = library(&repo, "/acme/widget", LibraryOrigin::OnDemand).await?;

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let error = LibraryVersion::find_or_fail(version.id)
        .await?
        .error
        .unwrap_or_default();
    assert!(error.contains("over the limit of 2 snippets"), "{error}");
    Ok(())
}

fn on_demand_cap_under_the_operator_cap() -> Application {
    app::testing::configure()
        .with_env("INGEST_MAX_FILES", "3")
        .with_env("ONDEMAND_MAX_FILES", "2")
        .create()
}

/// A repository past a files cap is not refused: the run keeps the best that fit.
#[laravel::test(app = on_demand_cap_under_the_operator_cap)]
async fn a_repository_past_the_files_cap_keeps_the_best_files(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let pages: Vec<(String, String)> = (0..5)
        .map(|i| {
            (
                format!("docs/{i}.md"),
                format!("# Page {i}\n\nWidget page {i} explains one more part of the API.\n"),
            )
        })
        .collect();
    let mut files: Vec<(&str, &str)> = pages
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    files.push(("LICENSE", MIT));
    let repo = Repo::new(&files);

    for (slug, origin, kept) in [
        ("/acme/widget", LibraryOrigin::OnDemand, 2),
        ("/acme/operator", LibraryOrigin::Operator, 3),
    ] {
        let (_, version) = library(&repo, slug, origin).await?;
        app.workflow(IndexLibraryVersion::new(version.id))
            .await
            .assert_completed();
        let documents = Document::query()
            .filter(Document::library_version_id.eq(version.id))
            .count()
            .await?;
        assert_eq!(documents, kept, "{slug}");
    }
    Ok(())
}

const LLMS: &str = "# Widget\n\n- [A](/a.md)\n- [B](/b.md)\n- [C](/c.md)\n";
const PAGE: &str = "# Page\n\nWidget pages explain one more part of the widget API each.\n";

/// Room for the llms.txt and one page.
fn few_on_demand_bytes() -> Application {
    app::testing::configure()
        .with_env("ONDEMAND_MAX_BYTES", (LLMS.len() + PAGE.len() + 10).to_string())
        .create()
}

/// An on-demand crawl downloaded up to `INGEST_MAX_TOTAL_BYTES` before the run refused it.
#[laravel::test(app = few_on_demand_bytes)]
async fn an_on_demand_crawl_stops_at_its_byte_cap(app: Application) -> laravel::Result<()> {
    let markdown = |body: &str| {
        client::response()
            .header("content-type", "text/markdown")
            .body(body.to_owned())
    };
    let http = fake_embeddings()
        .with("docs.test/llms.txt", markdown(LLMS))
        .with("docs.test/*.md", markdown(PAGE));
    let library = create!(Library {
        slug: "/llmstxt/docs.test",
        kind: LibraryKind::Llmstxt,
        title: "widget",
        description: "",
        repo_url: "https://docs.test/llms.txt",
        origin: LibraryOrigin::OnDemand,
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let documents = Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .count()
        .await?;
    assert_eq!(documents, 2, "the llms.txt and the page that fit");
    http.assert_not_sent(|request| request.url().ends_with("/c.md"));
    Ok(())
}

/// Review Focus 2: an owner listing nine tags gets one run for a lookup, not ten.
#[laravel::test]
async fn a_lookup_never_queues_more_than_one_version(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let tags: Vec<String> = (1..=9).map(|minor| format!("v1.{minor}.0")).collect();
    let listed: Vec<_> = tags.iter().map(|tag| json!({ "tag": tag })).collect();
    let config = json!({ "previousVersions": listed }).to_string();
    let repo = Repo::new(&[
        ("docs/guide.md", &sections(2)),
        ("LICENSE", MIT),
        ("context9.json", &config),
    ]);
    for tag in &tags {
        repo.tag(tag);
    }
    let (library, version) = library(&repo, "/acme/widget", LibraryOrigin::OnDemand).await?;
    let workflows = workflow::fake();

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let versions = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id))
        .count()
        .await?;
    assert_eq!(versions, 1);
    workflows.assert_nothing_started();
    Ok(())
}

fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .with_env("ONDEMAND_ENABLED", "true")
        .create()
}

async fn queued_on() -> laravel::Result<Vec<String>> {
    db::query!("SELECT queue FROM jobs ORDER BY id")
        .select_as::<String>()
        .await
}

#[laravel::test(app = database_queue)]
async fn on_demand_runs_use_their_own_queue(app: Application) -> laravel::Result<()> {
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
    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    assert_eq!(queued_on().await?, [ONDEMAND_QUEUE]);

    let repo = Repo::new(&[("docs/guide.md", &sections(1))]);
    app.command(&format!("library:add acme/demo --url {}", repo.url()))
        .await
        .assert_successful();
    assert_eq!(queued_on().await?, [ONDEMAND_QUEUE, "indexing"]);
    Ok(())
}

fn capped() -> Application {
    app::testing::configure()
        .with_envs([("ONDEMAND_ENABLED", "true"), ("LIBRARY_CAP", "2")])
        .create()
}

/// The cap counts every library but those disallowed or moved, and turns a lookup of a new one
/// away as busy, without registering it.
#[laravel::test(app = capped)]
async fn the_library_cap_stops_new_libraries(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with(
            "registry.npmjs.org/gadget/*",
            json!({ "repository": "github:acme/gadget" }),
        )
        .with(
            "api.github.com/repos/*",
            json!({ "stargazers_count": 500, "archived": false, "license": { "spdx_id": "MIT" } }),
        )
        .with("*", 404);
    let _workflows = workflow::fake();
    Library::factory().create().await?;
    create!(Library::factory() { state: LibraryState::Disallowed }).await?;
    create!(Library::factory() { state: LibraryState::Redirect }).await?;
    assert_eq!(Library::counted().await?, 1);

    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    assert_eq!(Library::counted().await?, 2);

    assert_eq!(ondemand::request_by_name("gadget").await?, Lookup::Busy);
    assert_eq!(Library::counted().await?, 2, "nothing more registered");
    assert!(Library::first_where(Library::slug.eq("/acme/gadget")).await?.is_none());
    Ok(())
}

fn sub_capped() -> Application {
    app::testing::configure()
        .with_envs([("ONDEMAND_ENABLED", "true"), ("ONDEMAND_LIBRARY_CAP", "1")])
        .create()
}

/// Lookups stop at their own share of the libraries, which an operator's do not count against.
#[laravel::test(app = sub_capped)]
async fn on_demand_libraries_have_their_own_cap(_app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with(
            "registry.npmjs.org/gadget/*",
            json!({ "repository": "github:acme/gadget" }),
        )
        .with(
            "api.github.com/repos/*",
            json!({ "stargazers_count": 500, "archived": false, "license": { "spdx_id": "MIT" } }),
        )
        .with("*", 404);
    let _workflows = workflow::fake();
    Library::factory().create().await?;

    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    assert_eq!(ondemand::request_by_name("gadget").await?, Lookup::Busy);
    assert_eq!(Library::counted().await?, 2);
    Ok(())
}

/// A first run that failed gives its place up, and takes one again only when there is one.
#[laravel::test(app = sub_capped)]
async fn a_failed_on_demand_library_holds_no_place(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "repository": "github:acme/widget" }),
        )
        .with(
            "api.github.com/repos/*",
            json!({ "stargazers_count": 500, "archived": false, "license": { "spdx_id": "MIT" } }),
        )
        .with("*", 404);
    let _workflows = workflow::fake();
    let failed =
        create!(Library::factory() { slug: "/acme/gizmo", title: "gizmo", origin: LibraryOrigin::OnDemand }).await?;
    create!(LibraryVersion::factory() { library: &failed, state: VersionState::Error }).await?;
    assert_eq!((Library::counted().await?, Library::counted_on_demand().await?), (0, 0));

    assert!(matches!(
        ondemand::request_by_name("widget").await?,
        Lookup::Pending { .. }
    ));
    app.travel(2.days());
    assert_eq!(ondemand::request_by_name("gizmo").await?, Lookup::Busy);
    assert_eq!(Library::counted_on_demand().await?, 1);
    Ok(())
}

async fn pending_on(queue_name: &str) -> laravel::Result<u64> {
    let manager = queue::manager();
    let sizes = manager.sizes(manager.default_connection(), queue_name).await?;
    Ok(sizes.map_or(0, |sizes| sizes.pending))
}

#[laravel::test(app = database_queue)]
async fn a_full_on_demand_queue_does_not_delay_an_operator_run(_app: Application) -> laravel::Result<()> {
    for _ in 0..20 {
        let library = create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
        let version = create!(LibraryVersion::factory() { library: &library }).await?;
        refresh::check_versions(&library, &[version], true).await?;
    }
    let operator = create!(Library::factory() { origin: LibraryOrigin::Operator }).await?;
    let version = create!(LibraryVersion::factory() { library: &operator }).await?;
    refresh::check_versions(&operator, &[version], true).await?;

    assert_eq!(pending_on(ONDEMAND_QUEUE).await?, 20);
    assert_eq!(
        pending_on("indexing").await?,
        1,
        "the operator's refresh waits behind no lookup's run"
    );
    Ok(())
}

fn on_demand() -> Application {
    app::testing::configure().with_env("ONDEMAND_ENABLED", "true").create()
}

/// Review ledger L10: an llms.txt has no licence to check and may be on any host.
#[laravel::test(app = on_demand)]
async fn llmstxt_fallback_is_off_by_default(_app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "registry.npmjs.org/widget/*",
            json!({ "name": "widget", "homepage": "https://docs.test/widget" }),
        )
        .with(
            "docs.test/llms.txt",
            "# Widget\n\n- [Guide](https://docs.test/guide.md)\n",
        )
        .with("*", 404);
    let workflows = workflow::fake();

    assert_eq!(ondemand::request_by_name("widget").await?, Lookup::Unknown);

    workflows.assert_nothing_started();
    assert_eq!(Library::query().count().await?, 0);
    http.assert_not_sent(|request| request.url().ends_with("/llms.txt"));
    Ok(())
}

/// Review ledger L8: a run past three stale windows read as "the indexer is not running" while
/// its embedding was still saving batches.
#[laravel::test]
async fn a_long_run_is_not_reported_as_stopped(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[("docs/guide.md", &sections(3)), ("LICENSE", MIT)]);
    let (_, version) = library(&repo, "/acme/widget", LibraryOrigin::OnDemand).await?;
    let staged = pipeline::fetch_and_stage(version.id, "a-long-run", false).await?;

    app.travel(175.minutes());
    embedding::embed_pending(version.id, staged.generation).await?;
    app.travel(5.minutes());
    assert!(
        matches!(status::status_of("/acme/widget").await?, Some(Status::Pending { .. })),
        "three hours in, its embedding saved a batch five minutes ago"
    );

    app.travel(46.minutes());
    assert_eq!(
        status::status_of("/acme/widget").await?,
        Some(Status::Failed {
            reason: "the indexer is not running".to_owned(),
            retry_in_seconds: 900,
        })
    );
    Ok(())
}

fn with_token() -> Application {
    app::testing::configure().with_env("GITHUB_TOKEN", "t").create()
}

/// Review ledger L9: the token path read GitHub's whole answer before checking its size.
#[laravel::test(app = with_token)]
async fn github_api_body_over_1mb_is_refused_without_reading_it_all(_app: Application) -> laravel::Result<()> {
    let padding = format!("{}\n", " ".repeat(1023)).repeat(2048);
    let _http = client::fake()
        .with(
            "api.github.com/repos/acme/declared",
            client::response()
                .header("content-length", "50000000")
                .json(json!({ "stargazers_count": 500 })),
        )
        .with(
            "api.github.com/repos/acme/undeclared",
            client::response().body(format!("{padding}{{}}")),
        );

    for name in ["declared", "undeclared"] {
        let answer = host::github_api(&format!("https://api.github.com/repos/acme/{name}")).await;
        let error = answer.expect_err(name).to_string();
        assert!(error.contains("larger than 1000000 bytes"), "{name}: {error}");
    }
    Ok(())
}

/// A library that serves any version holds a place, even when its default version never indexed.
#[laravel::test]
async fn a_library_serving_another_version_holds_a_place(_app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() { slug: "/acme/gizmo", origin: LibraryOrigin::OnDemand }).await?;
    create!(LibraryVersion::factory() { library: &library, state: VersionState::Error }).await?;
    create!(LibraryVersion::factory() { library: &library, label: "v1", is_default: false, generation: 1 }).await?;

    assert_eq!((Library::counted().await?, Library::counted_on_demand().await?), (1, 1));
    Ok(())
}
