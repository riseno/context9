mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use app::config::embeddings::Embeddings;
use app::ingest::embedding::{self, MAX_EMBED_CHARS};
use app::ingest::register;
use app::ingest::versions;
use app::models::{IndexRun, Library, LibraryKind, LibraryVersion, Snippet, VersionSource};
use app::workflows::IndexLibraryVersion;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use serde_json::{Value, json};
use support::git::Repo;
use support::slow_embeddings;

/// A vector that differs by input: its first component is the input's length.
fn vector_for(text: &str) -> Vec<f32> {
    let mut vector = vec![0.1; 768];
    vector[0] = text.len() as f32;
    vector
}

fn answer(request: &Request) -> Value {
    let inputs = request.data()["input"].as_array().cloned().unwrap_or_default();
    let data: Vec<Value> = inputs
        .iter()
        .enumerate()
        .map(|(index, text)| json!({ "index": index, "embedding": vector_for(text.as_str().unwrap_or_default()) }))
        .collect();
    json!({ "data": data })
}

fn embeddings() -> HttpFake {
    client::fake().with("*/embeddings", answer)
}

/// Every text the embeddings server was sent.
fn inputs(http: &HttpFake) -> Vec<String> {
    http.sent()
        .iter()
        .flat_map(|request| {
            request.data()["input"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|text| text.as_str().map(str::to_owned))
        })
        .collect()
}

fn three_files() -> Repo {
    Repo::new(&[
        ("docs/a.md", "# Alpha\n\nAlpha explains routing requests to handlers.\n"),
        ("docs/b.md", "# Beta\n\nBeta explains middleware around handlers.\n"),
        ("docs/c.md", "# Gamma\n\nGamma explains caching answers for a while.\n"),
    ])
}

async fn library_for(repo: &Repo) -> laravel::Result<(Library, LibraryVersion)> {
    let registered = register::register(LibraryKind::Git, "acme/demo", None, Some(&repo.url()))
        .await
        .expect("registered");
    Ok((registered.library, registered.version))
}

async fn index(app: &Application, version_id: u64) {
    app.workflow(IndexLibraryVersion::new(version_id))
        .await
        .assert_completed();
}

async fn reindex(app: &Application, version_id: u64) {
    app.workflow(IndexLibraryVersion::forced(version_id))
        .await
        .assert_completed();
}

async fn snippets(version_id: u64, generation: i32) -> laravel::Result<Vec<Snippet>> {
    Snippet::query()
        .filter(Snippet::library_version_id.eq(version_id) & Snippet::generation.eq(generation))
        .order_by(Snippet::position)
        .order_by(Snippet::content_hash)
        .get()
        .await
}

async fn embedding_stats(version_id: u64) -> laravel::Result<Value> {
    let run = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version_id))
        .order_by(IndexRun::id.desc())
        .first_or_fail()
        .await?;
    let mut embedding = run.stats.expect("stats")["embedding"].clone();
    // The tokens sent are the token budget's, tested with it.
    embedding.as_object_mut().expect("counts").remove("tokens");
    Ok(embedding)
}

#[laravel::test]
async fn reindexing_an_unchanged_repo_makes_zero_embedding_calls(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;
    let first = embeddings();
    index(&app, latest.id).await;
    let before = snippets(latest.id, 1).await?;
    assert_eq!(
        embedding_stats(latest.id).await?,
        json!({ "reused": 0, "embedded": before.len() })
    );
    drop(first);

    let http = embeddings();
    reindex(&app, latest.id).await;

    http.assert_nothing_sent();
    let after = snippets(latest.id, 2).await?;
    assert_eq!(
        embedding_stats(latest.id).await?,
        json!({ "reused": after.len(), "embedded": 0 })
    );
    let vectors = |rows: &[Snippet]| rows.iter().map(|row| row.embedding.clone()).collect::<Vec<_>>();
    assert_eq!(vectors(&after), vectors(&before));
    Ok(())
}

#[laravel::test]
async fn a_changed_file_embeds_only_its_snippets(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;
    {
        let _http = embeddings();
        index(&app, latest.id).await;
    }
    repo.advance(&[(
        "docs/b.md",
        "# Beta\n\nBeta now explains the middleware order around handlers.\n",
    )]);

    let http = embeddings();
    index(&app, latest.id).await;

    let sent = inputs(&http);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("middleware order around"), "{sent:?}");
    assert_eq!(embedding_stats(latest.id).await?, json!({ "reused": 2, "embedded": 1 }));
    Ok(())
}

#[laravel::test]
async fn a_new_version_reuses_the_default_versions_vectors(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    repo.tag("v1");
    repo.advance(&[("docs/c.md", "# Gamma\n\nGamma explains caching for a day.\n")]);
    let (library, latest) = library_for(&repo).await?;
    {
        let _http = embeddings();
        index(&app, latest.id).await;
    }
    let v1 = versions::add(&library, "v1", VersionSource::Operator)
        .await
        .expect("v1");

    let http = embeddings();
    index(&app, v1.id).await;

    let stats = embedding_stats(v1.id).await?;
    let sent = inputs(&http);
    assert_eq!(stats, json!({ "reused": 2, "embedded": 1 }), "v1 run: {stats}");
    assert!(sent.len() == 1 && sent[0].contains("caching answers"), "{sent:?}");
    Ok(())
}

#[laravel::test]
async fn a_different_model_does_not_reuse(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;
    {
        let _http = embeddings();
        index(&app, latest.id).await;
    }
    // As if another model had embedded the served rows.
    let other = Embeddings {
        model: "another-model".to_owned(),
        ..Embeddings::current()
    };
    for mut snippet in snippets(latest.id, 1).await? {
        let text = embedding::text(&snippet.title, &snippet.description, &snippet.content);
        update!(snippet {
            embed_hash: embedding::hash(&other, &text)
        })
        .await?;
    }

    let http = embeddings();
    reindex(&app, latest.id).await;

    assert_eq!(inputs(&http).len(), 3);
    assert_eq!(embedding_stats(latest.id).await?, json!({ "reused": 0, "embedded": 3 }));
    Ok(())
}

#[laravel::test]
fn text_differing_only_past_the_cut_shares_a_hash(_app: Application) {
    let config = Embeddings::current();
    let head = "x".repeat(MAX_EMBED_CHARS);
    let hash = |content: &str| embedding::hash(&config, &embedding::text("Title", "", content));

    assert_eq!(hash(&format!("{head}one")), hash(&format!("{head}two")));
    assert_ne!(hash(&format!("a{head}")), hash(&format!("b{head}")));
    assert_eq!(embedding::text("T", "D", &head).chars().count(), MAX_EMBED_CHARS);
    assert_eq!(hash("nul \u{0} inside").len(), 64);
    let other = Embeddings {
        model: "another-model".to_owned(),
        ..Embeddings::current()
    };
    assert_ne!(embedding::hash(&other, "same"), embedding::hash(&config, "same"));
    let prefixed = Embeddings {
        document_prefix: String::new(),
        ..Embeddings::current()
    };
    assert_ne!(embedding::hash(&prefixed, "same"), embedding::hash(&config, "same"));
}

#[laravel::test]
async fn a_failed_run_does_not_poison_reuse(app: Application) -> laravel::Result<()> {
    let pages: Vec<(String, String)> = (0..80)
        .map(|index| {
            (
                format!("docs/page{index}.md"),
                format!("# Page {index}\n\nPage number {index} explains one more thing about the library.\n"),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = pages
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let repo = Repo::new(&files);
    let (_, latest) = library_for(&repo).await?;
    // After two batches of 32, the last 16 snippets fail in every half down to one text, so the
    // step fails once.
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = requests.clone();
    let http = client::fake().with("*/embeddings", move |request: &Request| {
        match counter.fetch_add(1, Ordering::SeqCst) {
            2..=7 => client::response().status(500),
            _ => client::response().json(answer(request)),
        }
    });

    let run = app.workflow(IndexLibraryVersion::new(latest.id)).await;
    run.assert_retrying("embed");
    let embedded_before_retry = inputs(&http).len();
    app.travel(1.minutes());
    run.advance().await;
    run.assert_completed();

    let sent = inputs(&http);
    let mut unique = sent.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 80, "every snippet embedded once");
    assert_eq!(
        sent.len() - embedded_before_retry,
        80 - 64,
        "the retry sent only what was left"
    );
    assert!(
        snippets(latest.id, 1)
            .await?
            .iter()
            .all(|snippet| snippet.embedding.is_some())
    );
    Ok(())
}

#[laravel::test]
async fn hash_is_written_for_every_staged_snippet(app: Application) -> laravel::Result<()> {
    let _http = embeddings();
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;

    index(&app, latest.id).await;

    let config = Embeddings::current();
    for snippet in snippets(latest.id, 1).await? {
        let text = embedding::text(&snippet.title, &snippet.description, &snippet.content);
        assert_eq!(snippet.embed_hash, Some(embedding::hash(&config, &text)));
    }
    Ok(())
}

#[laravel::test]
async fn legacy_rows_without_a_hash_are_never_copied_from(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;
    {
        let _http = embeddings();
        index(&app, latest.id).await;
    }
    for mut snippet in snippets(latest.id, 1).await? {
        update!(snippet {
            embed_hash: None::<String>
        })
        .await?;
    }

    let http = embeddings();
    reindex(&app, latest.id).await;

    assert_eq!(inputs(&http).len(), 3);
    Ok(())
}

/// Two requests to the slow server (1.2 seconds each) outlast the timeout, one does not.
fn slow_server() -> Application {
    app::testing::configure()
        .with_env(
            "EMBEDDINGS_URL",
            format!("http://127.0.0.1:{}/v1", slow_embeddings().port),
        )
        .with_env("EMBEDDINGS_BATCH_SIZE", "2")
        .with_env("EMBEDDINGS_TIMEOUT_SECONDS", "2")
        .create()
}

/// Two runs shared one CPU server, and an embed call of two batches, waiting behind the
/// other run's, outlasted its timeout. A call is one batch, and one batch is in flight at a time.
#[laravel::test(app = slow_server)]
async fn a_slow_server_times_out_no_batch(_app: Application) -> laravel::Result<()> {
    let mut versions = Vec::new();
    for _ in 0..2 {
        let version = create!(LibraryVersion::factory() { generation: 1 }).await?;
        for _ in 0..4 {
            create!(Snippet::factory() { library_version: &version, generation: 1 }).await?;
        }
        versions.push(version.id);
    }

    let (first, second) = tokio::join!(
        embedding::embed_pending(versions[0], 1),
        embedding::embed_pending(versions[1], 1)
    );
    assert_eq!(first?.embedded, 4);
    assert_eq!(second?.embedded, 4);
    assert_eq!(slow_embeddings().most_at_once(), 1);
    Ok(())
}

/// A busy server failed the embed step's three tries within minutes, and the run for
/// good. The step now waits a busy server out for hours.
#[laravel::test]
async fn a_busy_server_does_not_fail_the_run(app: Application) -> laravel::Result<()> {
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;
    let busy = Arc::new(AtomicBool::new(true));
    let still_busy = busy.clone();
    let _http = client::fake().with("*/embeddings", move |request: &Request| {
        match still_busy.load(Ordering::SeqCst) {
            true => client::response().status(503),
            false => client::response().json(answer(request)),
        }
    });

    let run = app.workflow(IndexLibraryVersion::new(latest.id)).await;
    for _ in 0..6 {
        run.assert_retrying("embed");
        app.travel(1.hours());
        run.advance().await;
    }
    busy.store(false, Ordering::SeqCst);
    app.travel(1.hours());
    run.advance().await;
    run.assert_completed();
    Ok(())
}

fn batches_of_four() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_BATCH_SIZE", "4")
        .create()
}

/// A CPU server took over two minutes for one batch of long snippets, so every try of
/// the step timed out on the same batch. A batch the server cannot finish is sent again in halves.
#[laravel::test(app = batches_of_four)]
async fn a_batch_the_server_cannot_finish_is_sent_in_halves(_app: Application) -> laravel::Result<()> {
    let version = create!(LibraryVersion::factory() { generation: 1 }).await?;
    for _ in 0..4 {
        create!(Snippet::factory() { library_version: &version, generation: 1 }).await?;
    }
    let size = |request: &Request| request.data()["input"].as_array().map_or(0, Vec::len);
    let http = client::fake().with("*/embeddings", move |request: &Request| match size(request) {
        0..=2 => client::response().json(answer(request)),
        _ => client::response().status(503),
    });

    assert_eq!(embedding::embed_pending(version.id, 1).await?.embedded, 4);
    let sizes: Vec<usize> = http.sent().iter().map(size).collect();
    assert_eq!(sizes, [4, 2, 2]);
    Ok(())
}

fn one_batch_slices() -> Application {
    app::testing::configure()
        .with_env("EMBEDDINGS_BATCH_SIZE", "2")
        .with_env("EMBEDDINGS_SLICE_SECONDS", "0")
        .create()
}

/// One embed step of 3774 snippets held a worker for hours, past the queue's hour per
/// job, while other runs waited. A big library embeds in slices, each a job of its own.
#[laravel::test(app = one_batch_slices)]
async fn a_big_library_embeds_in_slices(app: Application) -> laravel::Result<()> {
    let _http = embeddings();
    let repo = three_files();
    let (_, latest) = library_for(&repo).await?;

    let run = app.workflow(IndexLibraryVersion::new(latest.id)).await;
    run.assert_sleeping();
    for _ in 0..10 {
        app.travel(1.minutes());
        run.advance().await;
    }
    run.assert_completed();
    run.assert_step_ran("embed 2");
    assert!(
        snippets(latest.id, 1)
            .await?
            .iter()
            .all(|snippet| snippet.embedding.is_some())
    );
    Ok(())
}
