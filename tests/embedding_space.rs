mod support;

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use app::ai::{self, Input};
use app::config::embeddings::Embeddings;
use app::config::production;
use app::ingest::embedding;
use app::ingest::pipeline::{self, Staged};
use app::ingest::register;
use app::models::{Document, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Snippet, VersionState};
use app::observability::metrics::{DOCUMENT_EMBEDS, EMBED_BUCKETS, Histogram, QUERY_EMBEDS};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use app::workflows::IndexLibraryVersion;
use laravel::config::ai::Ai;
use laravel::db::{self, Vector};
use laravel::http::client::{self, HttpFake};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::git::Repo;
use support::logs::Logs;
use support::{fake_embeddings, fake_embeddings_of, seed_demo, stuck_server};

// The migration names the app's config as `crate::config`, as it is compiled into the app.
mod config {
    pub use app::config::*;
}
#[path = "../database/migrations/2026_12_30_140000_embedding_space.rs"]
#[allow(dead_code, reason = "the test runs the backfill alone")]
mod embedding_space;

/// The hosted profile: OpenRouter's qwen3-embedding-8b shortened to 1024 dimensions.
const QWEN: [(&str, &str); 5] = [
    ("EMBEDDINGS_MODEL", "qwen/qwen3-embedding-8b"),
    ("EMBEDDINGS_DIMENSIONS", "1024"),
    ("EMBEDDINGS_REQUEST_DIMENSIONS", "1024"),
    ("EMBEDDINGS_DOCUMENT_PREFIX", ""),
    ("EMBEDDINGS_QUERY_PREFIX", ""),
];
const QWEN_SPACE: &str = "qwen/qwen3-embedding-8b@1024";
const NOMIC_SPACE: &str = "nomic-embed-text";
const CONTEXT: &str = "/api/v2/context?libraryId=/acme/demo&query=routing";

fn qwen() -> Application {
    app::testing::configure().with_envs(QWEN).create()
}

fn qwen_on_the_database_queue() -> Application {
    app::testing::configure()
        .with_envs(QWEN)
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

async fn ask(query: &str) -> laravel::Result<ContextOutcome> {
    let request = ContextRequest {
        library_id: "/acme/demo".parse().expect("library id"),
        query: query.to_owned(),
        language: None,
        version: None,
    };
    retrieval::query_context(&request, DEFAULT_TOKEN_BUDGET).await
}

async fn query_docs(app: &Application, query: &str) -> Value {
    let response = app
        .post("/mcp")
        .json(json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": "query-docs", "arguments": { "libraryId": "/acme/demo", "query": query } },
        }))
        .await;
    response.assert_ok();
    response.json()["result"].clone()
}

/// The self-hosted profile's settings, beside the configured ones.
fn nomic() -> Embeddings {
    Embeddings {
        model: "nomic-embed-text".to_owned(),
        dimensions: 768,
        request_dimensions: 0,
        document_prefix: "search_document: ".to_owned(),
        ..Embeddings::current()
    }
}

async fn demo_version() -> laravel::Result<LibraryVersion> {
    let library = Library::query()
        .filter(Library::slug.eq("/acme/demo"))
        .first_or_fail()
        .await?;
    library.versions().first_or_fail().await
}

#[laravel::test]
fn the_hash_keeps_nomic_and_separates_requested_dimensions(_app: Application) {
    let nomic = Embeddings::current();
    let sized = Embeddings {
        request_dimensions: 1024,
        ..nomic.clone()
    };
    let shorter = Embeddings {
        request_dimensions: 512,
        ..nomic.clone()
    };

    assert_eq!(nomic.space(), NOMIC_SPACE);
    assert_eq!(sized.space(), "nomic-embed-text@1024");
    // The hash of every vector stored before spaces existed: the demo and the eval corpus keep theirs.
    let before = hex::encode(Sha256::digest(
        "nomic-embed-text\0search_document: Routing maps paths.".as_bytes(),
    ));
    assert_eq!(embedding::hash(&nomic, "Routing maps paths."), before);
    assert_ne!(embedding::hash(&sized, "Routing maps paths."), before);
    assert_ne!(
        embedding::hash(&sized, "Routing maps paths."),
        embedding::hash(&shorter, "Routing maps paths.")
    );
}

/// An empty prefix counts as unset, so the hosted profile's "no prefixes" is the default of any
/// model but nomic-embed-text; a prefix that is set is sent whatever the model.
#[test]
fn only_nomic_gets_task_prefixes_by_default() {
    let prefixes = |env: &[(&str, &str)]| {
        let app = app::configure()
            .replace_env(laravel::config::Env::from_iter(env.iter().copied()))
            .create();
        let embeddings = app.config().section::<Embeddings>();
        (embeddings.document_prefix.clone(), embeddings.query_prefix.clone())
    };
    let none = (String::new(), String::new());

    let nomic = ("search_document: ".to_owned(), "search_query: ".to_owned());
    assert_eq!(prefixes(&[]), nomic);
    assert_eq!(prefixes(&[("EMBEDDINGS_MODEL", "nomic-embed-text:v1.5")]), nomic);
    assert_eq!(prefixes(&QWEN), none);
    assert_eq!(prefixes(&QWEN[..3]), none);
    let instruct = "Instruct: Find the documentation that answers the question\nQuery: ";
    assert_eq!(
        prefixes(&[QWEN[0], ("EMBEDDINGS_QUERY_PREFIX", instruct)]),
        (String::new(), instruct.to_owned())
    );
}

#[laravel::test(app = qwen)]
async fn a_version_served_in_another_space_answers_lexically(app: Application) -> laravel::Result<()> {
    let http = fake_embeddings_of(1024);
    seed_demo().await?;
    let mut version = demo_version().await?;
    // Finalized under nomic at 768, before the deployment moved to qwen at 1024.
    update!(version {
        embedding_space: NOMIC_SPACE
    })
    .await?;

    let response = app.get(CONTEXT).await;

    response.assert_ok();
    assert!(response.text().contains("### Routing"), "{}", response.text());
    http.assert_nothing_sent();
    let result = query_docs(&app, "routing").await;
    assert_eq!(result["isError"], false, "{result}");
    http.assert_nothing_sent();
    Ok(())
}

#[laravel::test(app = qwen)]
async fn a_finalized_reembed_serves_vectors_again(app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[
        ("docs/a.md", "# Alpha\n\nAlpha explains routing requests to handlers.\n"),
        ("docs/b.md", "# Beta\n\nBeta explains middleware around handlers.\n"),
    ]);
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    {
        let _http = fake_embeddings_of(1024);
        app.workflow(IndexLibraryVersion::new(registered.version.id))
            .await
            .assert_completed();
    }
    // As if nomic had embedded the served generation at 768.
    let nomic = nomic();
    let mut version = LibraryVersion::find_or_fail(registered.version.id).await?;
    for mut snippet in version.snippets().get().await? {
        let text = embedding::text(&snippet.title, &snippet.description, &snippet.content);
        update!(snippet {
            embed_hash: embedding::hash(&nomic, &text),
            embedding: Vector::from(vec![0.1; 768]),
        })
        .await?;
    }
    update!(version {
        embedding_space: NOMIC_SPACE
    })
    .await?;
    let http = fake_embeddings_of(1024);
    // No word of this question is in the docs: only the vectors can answer it.
    assert_eq!(ask("zebra quantum").await?, ContextOutcome::NotFound);
    http.assert_nothing_sent();

    app.command("library:reembed").await.assert_successful();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.embedding_space.as_deref(), Some(QWEN_SPACE));
    assert_eq!(version.generation, 2);
    let snippets = version.snippets().get().await?;
    assert!(!snippets.is_empty());
    for snippet in &snippets {
        assert_eq!(snippet.generation, 2);
        assert_eq!(snippet.embedding.as_ref().map(|vector| vector.len()), Some(1024));
    }
    let embedded = http.sent().len();
    assert!(matches!(ask("zebra quantum").await?, ContextOutcome::Found(_)));
    assert_eq!(http.sent().len(), embedded + 1, "the query was embedded");
    Ok(())
}

async fn library(slug: &str, state: LibraryState, origin: LibraryOrigin) -> laravel::Result<Library> {
    create!(Library::factory() { slug, state, origin }).await
}

async fn version(
    library: &Library,
    label: &str,
    generation: i32,
    space: Option<&str>,
    snippets: i64,
) -> laravel::Result<LibraryVersion> {
    create!(LibraryVersion::factory() {
        library: library,
        label,
        is_default: label == "latest",
        state: VersionState::Finalized,
        generation,
        total_snippets: snippets,
        embedding_space: space.map(str::to_owned),
    })
    .await
}

async fn queued_on() -> laravel::Result<Vec<String>> {
    db::query!("SELECT queue FROM jobs ORDER BY id")
        .select_as::<String>()
        .await
}

#[laravel::test(app = qwen_on_the_database_queue)]
async fn reembed_queues_each_stale_version_once(app: Application) -> laravel::Result<()> {
    let operator = library("/acme/operator", LibraryState::Active, LibraryOrigin::Operator).await?;
    version(&operator, "latest", 3, Some(NOMIC_SPACE), 40).await?;
    version(&operator, "v1", 1, None, 3).await?;
    version(&operator, "v2", 1, Some(QWEN_SPACE), 500).await?;
    version(&operator, "v3", 0, None, 0).await?;
    let on_demand = library("/acme/on-demand", LibraryState::Active, LibraryOrigin::OnDemand).await?;
    version(&on_demand, "latest", 1, Some("legacy@768"), 2).await?;
    let moved = library("/acme/moved", LibraryState::Redirect, LibraryOrigin::Operator).await?;
    version(&moved, "latest", 1, Some(NOMIC_SPACE), 7).await?;

    app.command("library:reembed")
        .await
        .assert_successful()
        .assert_error_output_contains("Queued 3 versions")
        .assert_error_output_contains("45 snippets");
    app.command("library:reembed")
        .await
        .assert_successful()
        .assert_error_output_contains("Queued 0 versions")
        .assert_error_output_contains("3 versions already have a run");

    let mut queues = queued_on().await?;
    queues.sort();
    assert_eq!(queues, ["indexing", "indexing", "ondemand"]);
    Ok(())
}

#[laravel::test]
async fn the_migration_backfills_the_space(_app: Application) -> laravel::Result<()> {
    let http = fake_embeddings();
    seed_demo().await?;
    let library = create!(Library::factory() { state: LibraryState::Active }).await?;
    let served_with = async |label: &str, generation: i32, embeddings: &[(i32, Option<usize>)]| {
        let version = version(&library, label, generation, None, 1).await?;
        for (generation, dimensions) in embeddings {
            create!(Snippet::factory() {
                library_version: &version,
                generation: *generation,
                embedding: dimensions.map(|dimensions| Vector::from(vec![0.1; dimensions])),
            })
            .await?;
        }
        Ok::<_, laravel::Error>(version)
    };
    let longer = served_with("latest", 1, &[(1, Some(1024))]).await?;
    let unembedded = served_with("v1", 1, &[(1, None)]).await?;
    // A run staging generation 3 in another space beside the served generation 2.
    let mid_run = served_with("v2", 2, &[(2, Some(768)), (3, Some(1024))]).await?;
    let unserved = served_with("v3", 0, &[(1, Some(768))]).await?;
    // As before the migration: no version records a space.
    db::query!("UPDATE library_versions SET embedding_space = NULL")
        .update()
        .await?;

    // Only the backfill: the column changes are already in the test database, and DDL here would
    // lock tables the tests running beside this one use.
    embedding_space::backfill().await?;

    let space = async |version: &LibraryVersion| {
        LibraryVersion::find_or_fail(version.id)
            .await
            .map(|version| version.embedding_space)
    };
    assert_eq!(space(&demo_version().await?).await?.as_deref(), Some(NOMIC_SPACE));
    assert_eq!(space(&longer).await?.as_deref(), Some("legacy@1024"));
    assert_eq!(space(&unembedded).await?, None);
    assert_eq!(space(&mid_run).await?.as_deref(), Some(NOMIC_SPACE));
    assert_eq!(space(&unserved).await?, None);
    // The demo keeps vector search without a re-embed: a question none of its words match is
    // answered from the vectors.
    assert!(matches!(ask("zebra quantum").await?, ContextOutcome::Found(_)));
    http.assert_sent_count(1);
    Ok(())
}

fn stuck_provider() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_URL", format!("http://127.0.0.1:{}/v1", stuck_server()))
        .with_env("EMBEDDINGS_QUERY_TIMEOUT_SECONDS", "1")
        .create()
}

#[laravel::test(app = stuck_provider)]
async fn a_failing_provider_falls_back_to_full_text_within_the_timeout(app: Application) -> laravel::Result<()> {
    seed_demo().await?;

    let started = Instant::now();
    let response = app.get(CONTEXT).await;
    response.assert_ok();
    assert!(response.text().contains("### Routing"), "{}", response.text());
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());

    let started = Instant::now();
    let result = query_docs(&app, "routing").await;
    assert_eq!(result["isError"], false, "{result}");
    assert!(
        result["content"][0]["text"]
            .as_str()
            .is_some_and(|text| text.contains("### Routing"))
    );
    assert!(started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
    Ok(())
}

#[laravel::test]
async fn a_provider_error_or_limit_falls_back_to_full_text(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    for status in [500, 503, 429] {
        let http = client::fake().with("*/embeddings", status).prevent_stray_requests();

        let response = app.get(CONTEXT).await;
        response.assert_ok();
        assert!(response.text().contains("### Routing"), "{status}: {}", response.text());
        let result = query_docs(&app, "routing").await;
        assert_eq!(result["isError"], false, "{status}: {result}");

        // Two queries, each embedded and, as it failed, once more.
        http.assert_sent_count(4);
    }
    Ok(())
}

fn two_cached_queries() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_QUERY_CACHE_ENTRIES", "2")
        .create()
}

#[laravel::test(app = two_cached_queries)]
async fn the_query_embedding_is_cached_briefly(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let http = fake_embeddings();
    let embedded = |http: &HttpFake| http.sent().len();

    ask("routing").await?;
    ask("routing").await?;
    assert_eq!(embedded(&http), 1, "the same query twice embeds once");
    ask("handlers").await?;
    ask("paths").await?;
    ask("routing").await?;
    assert_eq!(embedded(&http), 4, "the oldest query was evicted");
    ask("paths").await?;
    assert_eq!(embedded(&http), 4);
    app.travel(10.minutes());
    ask("paths").await?;
    assert_eq!(embedded(&http), 5, "kept for EMBEDDINGS_QUERY_CACHE_SECONDS (600) only");
    drop(http);

    let failing = client::fake().with("*/embeddings", 503);
    ask("route handlers").await?;
    drop(failing);
    let http = fake_embeddings();
    ask("route handlers").await?;
    assert_eq!(embedded(&http), 1, "a failed embedding is not cached");

    let config = Embeddings::current();
    let sized = Embeddings {
        request_dimensions: 1024,
        ..config.clone()
    };
    assert_ne!(ai::query_key(&config, "routing"), ai::query_key(&sized, "routing"));
    Ok(())
}

fn no_query_cache() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_QUERY_CACHE_SECONDS", "0")
        .create()
}

#[laravel::test(app = no_query_cache)]
async fn a_query_cache_of_0_seconds_keeps_nothing(_app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let http = fake_embeddings();

    ask("routing").await?;
    ask("routing").await?;

    http.assert_sent_count(2);
    Ok(())
}

const KEY: &str = "sk-or-v1-never-printed-0123456789abcdef";

fn hosted_with_a_key() -> Application {
    app::testing::configure()
        .with_envs(QWEN)
        .with_envs([
            ("EMBEDDINGS_URL", "https://embeddings.example/api/v1"),
            ("EMBEDDINGS_API_KEY", KEY),
            // Makes a problem that names the embeddings settings.
            ("EMBEDDINGS_REQUEST_DIMENSIONS", "512"),
        ])
        .create()
}

#[laravel::test(app = hosted_with_a_key)]
async fn the_api_key_is_never_printed(app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with(
            "*/embeddings",
            client::response()
                .status(401)
                .json(json!({ "error": { "message": "No auth credentials found", "code": 401 } })),
        )
        .prevent_stray_requests();
    seed_demo().await?;
    let logs = Logs::default();
    let pass = async || {
        let error = ai::embed(&["routing".to_owned()], Input::Query)
            .await
            .expect_err("refused");
        let response = app.get(CONTEXT).await;
        response.assert_ok();
        Ok::<_, laravel::Error>(format!("{error} {error:?} {}", response.text()))
    };
    let printed = {
        let _capture = tracing::subscriber::set_default(logs.clone());
        // As in api_keys.rs: a first pass registers every callsite on this thread's subscriber.
        pass().await?;
        tracing::callsite::rebuild_interest_cache();
        logs.clear();
        pass().await?
    };
    let config = app.config();
    let problems = production::problems(config);
    let printed = format!("{printed} {problems:?} {:?} {}", config.section::<Ai>(), logs.text());

    http.assert_sent(|request| request.has_header("authorization", &format!("Bearer {KEY}")));
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("`EMBEDDINGS_REQUEST_DIMENSIONS`")),
        "{problems:#?}"
    );
    assert!(logs.text().contains("query embedding failed"), "{}", logs.text());
    for window in 0..=KEY.len() - 12 {
        let text = &KEY[window..window + 12];
        assert!(!printed.contains(text), "{text:?} of the key in {printed}");
    }
    Ok(())
}

#[laravel::test(app = qwen)]
async fn a_vector_of_the_wrong_length_is_refused(_app: Application) -> laravel::Result<()> {
    // A provider that ignores `dimensions` answers at the model's 4096.
    let http = fake_embeddings_of(4096);
    let version = create!(LibraryVersion::factory() { generation: 1 }).await?;
    for _ in 0..2 {
        create!(Snippet::factory() { library_version: &version, generation: 1 }).await?;
    }

    let error = embedding::embed_pending(version.id, 1)
        .await
        .expect_err("4096 dimensions");

    assert!(error.to_string().contains("1024"), "{error}");
    http.assert_sent(|request| request.data()["dimensions"] == 1024);
    let stored = version.snippets().get().await?;
    assert!(stored.iter().all(|snippet| snippet.embedding.is_none()));
    Ok(())
}

/// A worker restarted with another model mid-run would embed the rest of the generation in its
/// space, beside vectors (and reused ones, by their hashes) of the space the run staged in.
#[laravel::test(app = qwen)]
async fn a_run_staged_in_another_space_embeds_nothing(_app: Application) -> laravel::Result<()> {
    let http = fake_embeddings_of(1024);
    let version = create!(LibraryVersion::factory() { generation: 0 }).await?;
    create!(Snippet::factory() { library_version: &version, generation: 1 }).await?;
    let staged = Staged {
        generation: 1,
        embedding_space: NOMIC_SPACE.to_owned(),
        ..Staged::default()
    };

    let error = pipeline::embed(version.id, &staged).await.expect_err("another space");

    assert!(error.to_string().contains("library:reembed"), "{error}");
    http.assert_nothing_sent();
    Ok(())
}

/// Fix round 1: a run staged by the binary before spaces carries none; after a switch to qwen its
/// next slice took the configured space, copied the nomic vectors its hashes matched, embedded the
/// rest at 1024, and finalized a generation whose every vector query failed.
#[laravel::test(app = qwen)]
async fn a_run_staged_before_spaces_never_copies_a_vector_of_another_length(app: Application) -> laravel::Result<()> {
    seed_demo().await?;
    let mut version = demo_version().await?;
    update!(version {
        embedding_space: NOMIC_SPACE
    })
    .await?;
    let document = create!(Document::factory() {
        library_version: &version,
        generation: 2,
        path: "docs/routing.md",
        title: "Routing",
    })
    .await?;
    // The served 768 vectors and the staged copies of their text share nomic's hashes.
    for mut snippet in version.snippets().get().await? {
        let text = embedding::text(&snippet.title, &snippet.description, &snippet.content);
        let hash = embedding::hash(&nomic(), &text);
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 2,
            kind: snippet.kind,
            title: snippet.title.as_str(),
            description: snippet.description.as_str(),
            language: snippet.language.clone(),
            code: snippet.code.clone(),
            content: snippet.content.as_str(),
            source_url: snippet.source_url.as_str(),
            embed_hash: hash.as_str(),
        })
        .await?;
        update!(snippet { embed_hash: hash }).await?;
    }
    // The step result as that binary persisted it.
    let staged: Staged = serde_json::from_value(json!({
        "generation": 2, "commit_sha": "abc", "documents": 1, "snippets": 2, "tokens": 20,
    }))?;
    assert_eq!(staged.embedding_space, QWEN_SPACE);
    let _http = fake_embeddings_of(1024);

    let embedded = pipeline::embed(version.id, &staged).await?;

    assert_eq!((embedded.reused, embedded.embedded), (0, 2));
    let staged_rows = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id) & Snippet::generation.eq(2))
        .get()
        .await?;
    let lengths: Vec<_> = staged_rows
        .iter()
        .map(|snippet| snippet.embedding.as_ref().map(|vector| vector.len()))
        .collect();
    assert_eq!(lengths, [Some(1024), Some(1024)]);
    pipeline::finalize(version.id, &staged).await?;
    let response = app.get(CONTEXT).await;
    response.assert_ok();
    assert!(response.text().contains("### Routing"), "{}", response.text());
    Ok(())
}

/// A generation mixed before reuse checked lengths answers from the vectors of the query's length
/// and from full text, not a 500.
#[laravel::test(app = qwen)]
async fn a_generation_of_mixed_lengths_still_answers(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings_of(1024);
    // Labelled qwen@1024 by the factory, with 768-long vectors.
    seed_demo().await?;
    let version = demo_version().await?;
    let document = Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .first_or_fail()
        .await?;
    create!(Snippet::factory() {
        library_version: &version,
        document: &document,
        generation: 1,
        title: "Middleware",
        content: "Middleware wraps every handler.",
        embedding: Vector::from(vec![0.1; 1024]),
    })
    .await?;

    let response = app.get(CONTEXT).await;

    response.assert_ok();
    let text = response.text();
    assert!(
        text.contains("### Routing") && text.contains("### Middleware"),
        "{text}"
    );
    Ok(())
}

#[test]
fn the_embed_histogram_counts_each_call_in_its_buckets() {
    let histogram = Histogram::new();

    histogram.observe(Duration::from_millis(25));
    histogram.observe(Duration::from_secs(3));
    histogram.observe(Duration::from_secs(500));

    let snapshot = histogram.snapshot();
    assert_eq!(
        EMBED_BUCKETS,
        [0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0]
    );
    assert_eq!(
        snapshot.buckets,
        [1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 2],
        "at or under each bound"
    );
    assert_eq!(snapshot.count, 3);
    assert!(
        (snapshot.sum_seconds - 503.025).abs() < 1e-9,
        "{}",
        snapshot.sum_seconds
    );
}

#[laravel::test]
async fn every_embed_call_is_timed_by_kind(_app: Application) -> laravel::Result<()> {
    // Other tests embed at the same time, so only growth is certain.
    let queries = QUERY_EMBEDS.seconds.snapshot().count;
    let documents = DOCUMENT_EMBEDS.seconds.snapshot().count;
    let failures = QUERY_EMBEDS.failures.load(Ordering::Relaxed);
    {
        let _http = fake_embeddings();
        ai::embed(&["routing".to_owned()], Input::Query).await?;
        ai::embed(&["routing".to_owned()], Input::Document).await?;
    }
    let _http = client::fake().with("*/embeddings", 503);
    assert!(ai::embed(&["routing".to_owned()], Input::Query).await.is_err());

    assert!(QUERY_EMBEDS.seconds.snapshot().count >= queries + 2);
    assert!(DOCUMENT_EMBEDS.seconds.snapshot().count > documents);
    assert!(QUERY_EMBEDS.failures.load(Ordering::Relaxed) > failures);
    Ok(())
}
