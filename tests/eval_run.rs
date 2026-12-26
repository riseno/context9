use app::config::retrieval::Retrieval;
use app::eval::metrics::Summary;
use app::eval::question;
use app::eval::run::{self, Report};
use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest};
use context9_core::format_context;
use context9_parser::count_tokens;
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

/// Two questions of one library, both a first hit, with 100 answer tokens each.
fn scored() -> Report {
    let questions = ["demo-a-1", "demo-b-1"].map(|id| {
        json!({
            "id": id, "library": "/acme/demo", "kind": "howto", "split": "tune", "returned": [],
            "judged": { "rank_of_first_hit": 1, "found": 1, "expected": 1, "tokens": 10, "relevant_tokens": 10,
                        "duplicate_tokens": 0, "history_tokens": 0, "asks_version": false, "latency_ms": 1,
                        "answer_tokens": 100 },
        })
    });
    let mut report: Report = serde_json::from_value(json!({
        "summary": Summary::default(), "by_library": {}, "by_kind": {}, "by_split": {},
        "unindexed": [], "questions": questions,
    }))
    .unwrap();
    report.summarize();
    report
}

#[test]
fn strict_passes_equal_reports() {
    assert_eq!(run::strict_regressions(&scored(), &scored()), Vec::<String>::new());
}

#[test]
fn strict_flags_a_lower_hit_at_1() {
    let mut worse = scored();
    worse.questions[0].judged.rank_of_first_hit = Some(2);

    let lines = run::strict_regressions(&worse, &scored());

    let hit: Vec<&String> = lines.iter().filter(|line| line.starts_with("all: hit@1 ")).collect();
    assert_eq!(hit, ["all: hit@1 worse, 1.0000 before, 0.5000 now"]);
    assert!(
        lines
            .iter()
            .all(|line| line.contains("hit@1 ") || line.contains("MRR ")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("split tune: hit@1 ")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.starts_with("/acme/demo: hit@1 ")),
        "{lines:?}"
    );
}

#[test]
fn strict_flags_more_answer_tokens() {
    let mut longer = scored();
    longer.questions[0].judged.answer_tokens += 1;

    let lines = run::strict_regressions(&longer, &scored());

    assert_eq!(lines[0], "all: answer_tokens worse, 100.0000 before, 100.5000 now");
    assert!(lines.iter().all(|line| line.contains("answer_tokens ")), "{lines:?}");
}

#[test]
fn strict_ignores_questions_in_one_report_only() {
    let mut more = scored();
    let mut added = more.questions[0].clone();
    added.id = "demo-new-1".into();
    added.judged.rank_of_first_hit = None;
    added.judged.answer_tokens = 9000;
    more.questions.push(added);

    assert_eq!(run::strict_regressions(&more, &scored()), Vec::<String>::new());
    assert_eq!(more.only_here(&scored()), ["demo-new-1"]);
    assert!(scored().only_here(&more).is_empty());
    let rows = run::before_after(&scored(), &more);
    assert!(rows.contains("| before | all | 2 |"), "{rows}");
    assert!(rows.contains("| after | all | 2 |"), "{rows}");
}

#[test]
fn strict_fails_when_no_question_is_shared() {
    let mut renamed = scored();
    for result in &mut renamed.questions {
        result.id.push_str("-renamed");
    }

    let lines = run::strict_regressions(&renamed, &scored());

    assert_eq!(lines[0], "nothing compared: the two reports share no question");
}

#[test]
fn strict_fails_on_a_question_only_the_baseline_scored() {
    let mut fewer = scored();
    fewer.questions.pop();

    assert_eq!(
        run::strict_regressions(&fewer, &scored()),
        ["only_in_baseline: demo-b-1"]
    );
}

#[test]
fn strict_fails_on_a_failed_query() {
    let mut failed = scored();
    failed.failed.push("demo-a-1: no embeddings".into());

    assert_eq!(
        run::strict_regressions(&failed, &scored()),
        ["failed: demo-a-1: no embeddings"]
    );
}

#[test]
fn strict_flags_a_changed_expected_set() {
    let mut changed = scored();
    for result in &mut changed.questions {
        result.judged.expected = 2;
        result.judged.found = 2;
    }
    changed.summarize();

    assert_eq!(
        run::strict_regressions(&changed, &scored()),
        [
            "demo-a-1: expected sections changed, 1 before, 2 now",
            "demo-b-1: expected sections changed, 1 before, 2 now"
        ]
    );
}

#[test]
fn a_filtered_run_is_compared_with_the_baseline_filtered_alike() {
    let mut one = scored();
    one.retain(|result| result.id == "demo-a-1");
    let mut baseline = scored();
    baseline.retain(|result| result.id == "demo-a-1");

    assert_eq!(baseline.summary.questions, 1);
    assert_eq!(run::strict_regressions(&one, &baseline), Vec::<String>::new());
}

#[test]
fn strict_says_what_it_did_not_compare() {
    let mut old = scored();
    for result in &mut old.questions {
        result.judged.answer_tokens = 0;
    }
    old.summarize();
    let mut now = scored();
    let mut added = now.questions[0].clone();
    added.id = "demo-new-1".into();
    now.questions.push(added);

    assert_eq!(
        run::strict_notes(&now, &old),
        [
            "only_in_new, not compared: demo-new-1",
            "answer_tokens not compared: the baseline did not measure it"
        ]
    );
    assert!(run::strict_notes(&scored(), &scored()).is_empty());
}

#[test]
fn an_old_baseline_without_answer_tokens_still_loads() {
    let old: Report = serde_json::from_str(include_str!("../eval/baseline.json")).unwrap();
    assert_eq!((old.summary.answer_tokens, old.summary.answer_tokens_p95), (0.0, 0.0));

    let mut now = old.clone();
    for result in &mut now.questions {
        result.judged.answer_tokens = 100;
    }

    assert_eq!(run::strict_regressions(&now, &old), Vec::<String>::new());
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
    let request = ContextRequest {
        library_id: "/acme/demo".parse()?,
        query: "How do I keep two signers apart?".into(),
        language: None,
        version: None,
    };
    let ContextOutcome::Found(answer) = retrieval::query_context(&request, 5000).await? else {
        panic!("the library is served");
    };
    let rendered = count_tokens(&format_context(&answer.snippets, answer.note.as_deref()));
    assert_eq!(report.summary.answer_tokens, f64::from(rendered));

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
        Summary {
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

#[laravel::test]
async fn a_question_that_names_a_version_is_checked_against_it(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed().await?;
    let library = Library::first_where(Library::slug.eq("/acme/demo"))
        .await?
        .expect("seeded");
    let v3 = create!(LibraryVersion::factory() {
        library: &library,
        label: "v3",
        is_default: false,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 1,
    })
    .await?;
    let document = create!(Document::factory() { library_version: &v3, generation: 1, path: "docs-v3/old.md" }).await?;
    create!(Snippet::factory() {
        library_version: &v3,
        document: &document,
        generation: 1,
        title: "The old salt",
        embedding: Vector::from(axis(0)),
    })
    .await?;
    let ask = |id: &str, version: &str| {
        json!({ "id": id, "query": "how is the salt used when signing", "kind": "howto", "version": version,
                "expect": [{ "path": "docs-v3/old.md" }] })
    };
    let dir = question_dir("version", json!([ask("demo-old-1", "v3"), ask("demo-none-1", "v2")]));
    let questions = question::load(&dir)?;

    let failures = run::check(&questions).await?;
    let report = run::run(&questions, 5000, &Retrieval::current()).await?;

    assert_eq!(failures, ["demo-none-1: docs-v3/old.md is not indexed"]);
    assert_eq!(report.questions.len(), 1);
    assert_eq!(report.questions[0].judged.rank_of_first_hit, Some(1));
    Ok(())
}
