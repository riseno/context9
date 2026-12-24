use app::config::retrieval::Retrieval;
use app::eval::question;
use app::eval::run::{self, Report};
use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use laravel::db::Vector;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

fn axis(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    vector[index] = 1.0;
    vector
}

/// Embeds every query as `axis(0)`.
fn fake_query_embeddings() -> HttpFake {
    client::fake().with("*/embeddings", |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": axis(0) }))
            .collect();
        json!({ "data": data })
    })
}

/// `/acme/demo` serving three sections, the one about salts nearest to every query.
async fn seed() -> laravel::Result<()> {
    let library =
        create!(Library::factory() { slug: "/acme/demo", title: "Demo", state: LibraryState::Active }).await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 3,
    })
    .await?;
    for (path, title, axis_index) in [
        ("docs/signing.md", "The Salt", 0),
        ("docs/tokens.md", "Tokens", 1),
        ("CHANGES.rst", "Version 2.0", 2),
    ] {
        let document = create!(Document::factory() { library_version: &version, generation: 1, path }).await?;
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 1,
            kind: SnippetKind::Info,
            title,
            content: format!("{title} explained."),
            embedding: Vector::from(axis(axis_index)),
        })
        .await?;
    }
    Ok(())
}

fn question_dir(name: &str, questions: Value) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("context9-eval-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({ "library": "/acme/demo", "questions": questions });
    std::fs::write(dir.join("demo.json"), file.to_string()).unwrap();
    dir
}

#[laravel::test]
async fn eval_run_scores_a_hit_and_check_finds_a_missing_path(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed().await?;
    let dir = question_dir(
        "run",
        json!([
            { "id": "demo-salt-1", "query": "How do I keep two signers apart?", "kind": "howto",
              "expect": [{ "path": "docs/signing.md", "heading": "salt" }] },
            { "id": "demo-typo-1", "query": "Where is the guide that does not exist?", "kind": "concept",
              "expect": [{ "path": "docs/missing.md" }] },
        ]),
    );
    let questions = question::load(&dir)?;

    let report = run::run(&questions, 5000, &Retrieval::current()).await?;

    assert_eq!(report.summary.questions, 1);
    assert_eq!(report.summary.hit_at_1, 1.0);
    assert_eq!(report.unindexed, ["demo-typo-1"]);
    assert_eq!(report.questions[0].returned[0].title, "The Salt");

    let failures = run::check(&questions).await?;
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].starts_with("demo-typo-1: docs/missing.md"), "{failures:?}");

    let mut better = report.clone();
    better.summary.hit_at_5 += 0.1;
    assert!(run::regressions(&report, &report, 0.02).is_empty());
    assert_eq!(run::regressions(&report, &better, 0.02).len(), 1);
    let mut more_code = report.clone();
    more_code.summary.code_at_10 += 0.1;
    assert_eq!(
        run::regressions(&report, &more_code, 0.02),
        ["all: code@10 fell from 0.100 to 0.000"]
    );
    assert!(report.markdown().contains("| MRR | code@10 |"), "{}", report.markdown());
    let mut fewer = report.clone();
    fewer.summary.questions = 0;
    assert_eq!(
        run::regressions(&fewer, &report, 0.02),
        ["all: 0 questions scored, 1 before"],
        "a parser regression that drops sections shrinks the scored set"
    );

    // A baseline read back from JSON compares equal to the report it was written from.
    let mut elevenths = report.clone();
    elevenths.summary.hit_at_5 = 10.0 / 11.0;
    elevenths.summary.mrr = 29.0 / 36.0;
    let read_back: run::Report = serde_json::from_str(&serde_json::to_string(&elevenths)?)?;
    assert!(run::regressions(&elevenths, &read_back, 0.0).is_empty());
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// The review's M1: a query that fails is a miss the report names, not the end of the run, so the
/// full-text fallback can be measured with no embeddings server.
#[laravel::test]
async fn a_failed_query_is_scored_as_a_miss(_app: Application) -> laravel::Result<()> {
    let _http = client::fake().with("*/embeddings", 503);
    seed().await?;
    let dir = question_dir(
        "failed",
        json!([
            { "id": "demo-salt-1", "query": "salt", "kind": "howto",
              "expect": [{ "path": "docs/signing.md", "heading": "salt" }] },
            { "id": "demo-zebra-1", "query": "zebra", "kind": "concept",
              "expect": [{ "path": "docs/tokens.md" }] },
        ]),
    );

    let report = run::run(&question::load(&dir)?, 5000, &Retrieval::current()).await?;

    assert_eq!((report.summary.questions, report.summary.hit_at_1), (2, 0.5));
    assert_eq!(report.failed.len(), 1, "{:?}", report.failed);
    assert!(report.failed[0].starts_with("demo-zebra-1: "), "{:?}", report.failed);
    assert!(report.markdown().contains("Failed, scored as misses: demo-zebra-1: "));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// Upstream's client reads a Benchmark Score out of 100.
#[laravel::test]
async fn the_benchmark_score_is_mrr_out_of_100(_app: Application) -> laravel::Result<()> {
    seed().await?;
    let mut report = Report::default();
    report.by_library.insert(
        "/acme/demo".to_owned(),
        app::eval::metrics::Summary {
            questions: 8,
            mrr: 0.7374,
            ..Default::default()
        },
    );

    assert_eq!(run::record_benchmark(&report).await?, 1);

    let library = Library::first_where(Library::slug.eq("/acme/demo")).await?.unwrap();
    assert_eq!(library.benchmark_score, Some(73.7));
    Ok(())
}

#[laravel::test]
async fn empty_question_set_reports_zeros(_app: Application) -> laravel::Result<()> {
    let report = run::run(&[], 5000, &Retrieval::current()).await?;

    assert_eq!(report, Report::default());
    assert!(
        report.markdown().contains("| all | 0 | 0.000 |"),
        "{}",
        report.markdown()
    );
    Ok(())
}

#[laravel::test]
async fn check_names_an_inactive_library_and_an_unmatched_heading(_app: Application) -> laravel::Result<()> {
    seed().await?;
    let dir = question_dir(
        "check",
        json!([
            { "id": "demo-heading-1", "query": "How are tokens made and checked?", "kind": "concept",
              "expect": [{ "path": "docs/tokens.md", "heading": "Serializers" }] },
        ]),
    );
    let mut questions = question::load(&dir)?;
    questions.push(question::Question {
        id: "other-thing-1".into(),
        library: "/acme/unknown".into(),
        ..questions[0].clone()
    });

    let failures = run::check(&questions).await?;

    assert_eq!(failures.len(), 2, "{failures:?}");
    assert!(
        failures[0].starts_with("demo-heading-1: no section of docs/tokens.md"),
        "{failures:?}"
    );
    assert!(
        failures[1].starts_with("other-thing-1: /acme/unknown is not an active library"),
        "{failures:?}"
    );
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[laravel::test]
async fn licences_compare_stored_with_expected(_app: Application) -> laravel::Result<()> {
    seed().await?;
    for (slug, license) in [("/acme/mit", Some("MIT")), ("/acme/host", Some("Unlicense"))] {
        create!(Library::factory() { slug, license: license.map(str::to_owned), state: LibraryState::Active }).await?;
    }
    let dir = question_dir("licences", json!([]));
    let corpus = dir.join("libraries.json");
    std::fs::write(
        &corpus,
        json!([
            { "slug": "/acme/demo", "license": "MIT" },
            { "slug": "/acme/mit", "license": "MIT" },
            { "slug": "/acme/host", "license": null },
            { "slug": "/acme/missing", "license": "MIT" },
        ])
        .to_string(),
    )?;

    let licences = run::licences(&corpus).await?;

    let failing: Vec<&str> = licences
        .iter()
        .filter(|licence| !licence.matches())
        .map(|licence| licence.slug.as_str())
        .collect();
    assert_eq!(failing, ["/acme/demo", "/acme/missing"]);
    assert_eq!(licences[2].stored.as_deref(), Some("Unlicense"));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
