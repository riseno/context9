mod support;

use app::config::retrieval::Retrieval;
use app::ingest::select::is_history;
use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use app::retrieval::rank::{self, Ranked};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use context9_core::ContextSnippet;
use laravel::db::{self, Vector};
use laravel::model::create;
use laravel::testing::prelude::*;
use support::{axis, fake_query_embeddings};

/// `/acme/demo` serving `snippets`, each a title, content, language and embedding, in this order.
async fn seed(snippets: Vec<(&str, &str, Option<&str>, Vec<f32>)>) -> laravel::Result<()> {
    let library = create!(Library::factory() { slug: "/acme/demo", state: LibraryState::Active }).await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        is_default: true,
        state: VersionState::Finalized,
        generation: 1,
    })
    .await?;
    let document =
        create!(Document::factory() { library_version: &version, generation: 1, path: "docs/guide.md" }).await?;
    for (title, content, language, embedding) in snippets {
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 1,
            kind: if language.is_some() { SnippetKind::Code } else { SnippetKind::Info },
            title,
            content,
            language: language.map(str::to_owned),
            embedding: Vector::from(embedding),
        })
        .await?;
    }
    Ok(())
}

fn request(query: &str, language: Option<&str>) -> ContextRequest {
    ContextRequest {
        library_id: "/acme/demo".parse().expect("library id"),
        query: query.to_owned(),
        language: language.map(str::to_owned),
        version: None,
    }
}

fn titles(outcome: ContextOutcome) -> Vec<String> {
    match outcome {
        ContextOutcome::Found(answer) => answer.snippets.into_iter().map(|snippet| snippet.title).collect(),
        ContextOutcome::NotFound | ContextOutcome::Busy => panic!("/acme/demo not found"),
    }
}

async fn tuned(request: &ContextRequest, tuning: &Retrieval) -> laravel::Result<Vec<String>> {
    Ok(titles(
        retrieval::query_context_tuned(request, DEFAULT_TOKEN_BUDGET, tuning).await?,
    ))
}

fn with(settings: &[(&str, &str)]) -> Retrieval {
    let mut tuning = Retrieval::current();
    for (key, value) in settings {
        tuning.set(key, value).expect("setting");
    }
    tuning
}

#[laravel::test]
async fn default_tuning_reproduces_the_sql_order(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let mut near = axis(0);
    near[1] = 0.3;
    seed(vec![
        ("vector only", "Unrelated prose about colors.", None, axis(0)),
        ("text only", "Middleware wraps every request.", None, axis(5)),
        ("both", "Middleware runs before handlers.", None, near),
    ])
    .await?;
    let asked = request("middleware", None);

    let order = tuned(&asked, &Retrieval::current()).await?;

    assert_eq!(order, ["both", "text only", "vector only"]);
    assert_eq!(
        titles(retrieval::query_context(&asked, DEFAULT_TOKEN_BUDGET).await?),
        order
    );
    Ok(())
}

#[laravel::test]
async fn weights_change_the_order(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed(vec![
        ("nearest", "Unrelated prose about colors.", None, axis(0)),
        ("worded", "Middleware wraps every request.", None, axis(5)),
    ])
    .await?;
    let asked = request("middleware", None);

    assert_eq!(tuned(&asked, &with(&[("vector_weight", "0")])).await?[0], "worded");
    assert_eq!(tuned(&asked, &with(&[("fts_weight", "0")])).await?[0], "nearest");
    Ok(())
}

#[laravel::test]
async fn language_boost_applies_to_the_requested_language(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed(vec![
        ("rust", "Define routes with handlers alpha", Some("rust"), axis(0)),
        ("python", "Define routes with handlers bravo", Some("python"), axis(0)),
    ])
    .await?;
    let default = Retrieval::current();

    assert_eq!(tuned(&request("routes", None), &default).await?, ["rust", "python"]);
    assert_eq!(
        tuned(&request("routes", Some("Python")), &default).await?,
        ["python", "rust"]
    );
    assert_eq!(
        tuned(&request("routes", Some("Python")), &with(&[("language_boost", "1")])).await?,
        ["rust", "python"]
    );
    Ok(())
}

fn no_language_boost() -> Application {
    app::testing::configure()
        .with_env("RETRIEVAL_LANGUAGE_BOOST", "0")
        .create()
}

/// `RETRIEVAL_LANGUAGE_BOOST=0` turned the added boost off; multiplied, it would sink every
/// snippet in the requested language, so 0 or less is still off.
#[laravel::test(app = no_language_boost)]
async fn a_language_boost_of_zero_is_off(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed(vec![
        ("rust", "Define routes with handlers alpha", Some("rust"), axis(0)),
        ("python", "Define routes with handlers bravo", Some("python"), axis(0)),
    ])
    .await?;
    let mut tuning = Retrieval::current();
    assert_eq!(tuning.language_boost, 1.0);

    assert_eq!(
        tuned(&request("routes", Some("Rust")), &tuning).await?,
        tuned(&request("routes", None), &tuning).await?
    );
    // Nor is 0.02, the value an environment kept from when the boost was added to the score.
    for value in ["0", "-1", "0.02"] {
        tuning.set("language_boost", value).expect("language_boost");
        assert_eq!(tuning.language_boost, 1.0, "{value}");
    }
    Ok(())
}

fn out_of_range() -> Application {
    app::testing::configure()
        .with_env("RETRIEVAL_CANDIDATES", "0")
        .with_env("RETRIEVAL_RRF_K", "-1")
        .create()
}

/// `RETRIEVAL_CANDIDATES=0` broke every query and `RETRIEVAL_RRF_K=-1` divided a
/// first place by zero.
#[laravel::test(app = out_of_range)]
async fn settings_out_of_range_are_taken_at_their_bounds(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed(vec![("The Salt", "Salt the hash.", None, axis(0))]).await?;

    let tuning = Retrieval::current();

    assert_eq!((tuning.candidates, tuning.rrf_k), (1, 0.0));
    assert_eq!(tuned(&request("salt", None), &tuning).await?, ["The Salt"]);
    Ok(())
}

#[laravel::test]
async fn set_rejects_unknown_keys_and_bad_numbers(_app: Application) -> laravel::Result<()> {
    let mut tuning = Retrieval::current();
    assert_eq!(tuning.rrf_k, 60.0);

    tuning.set("rrf_k", "30").expect("rrf_k");
    tuning.set("candidates", "80").expect("candidates");

    assert_eq!((tuning.rrf_k, tuning.candidates), (30.0, 80));
    for (key, value) in [
        ("rrf", "30"),
        ("rrf_k", "thirty"),
        ("rrf_k", "NaN"),
        ("rrf_k", "-1"),
        ("candidates", "0"),
        ("candidates", "1.5"),
    ] {
        assert!(tuning.set(key, value).is_err(), "{key}={value}");
    }
    Ok(())
}

fn entry(document_id: u64, title: &str, score: f64) -> Ranked {
    Ranked {
        snippet: ContextSnippet {
            kind: "info".to_owned(),
            title: title.to_owned(),
            description: String::new(),
            language: None,
            code: None,
            content: format!("{title} {score}"),
            source_url: String::new(),
            token_count: 10,
            page_title: None,
            source_file: "docs/guide.md".to_owned(),
        },
        document_id,
        score,
    }
}

fn kept(ranked: &[Ranked]) -> Vec<(u64, &str, f64)> {
    ranked
        .iter()
        .map(|entry| (entry.document_id, entry.snippet.title.as_str(), entry.score))
        .collect()
}

#[test]
fn a_section_keeps_its_best_snippet() {
    let ranked = || {
        vec![
            entry(1, "The Salt", 0.9),
            entry(1, "The Salt", 0.8),
            entry(2, "Tokens", 0.75),
            entry(1, "The Salt", 0.7),
            entry(1, "The Salt", 0.6),
        ]
    };

    assert_eq!(
        kept(&rank::collapse_sections(ranked(), 1)),
        [(1, "The Salt", 0.9), (2, "Tokens", 0.75)]
    );
    assert_eq!(
        kept(&rank::collapse_sections(ranked(), 2)),
        [(1, "The Salt", 0.9), (1, "The Salt", 0.8), (2, "Tokens", 0.75)]
    );
    assert_eq!(rank::collapse_sections(ranked(), 0).len(), 5);
}

fn coded(document_id: u64, title: &str, score: f64) -> Ranked {
    let mut entry = entry(document_id, title, score);
    entry.snippet.kind = "code".to_owned();
    entry
}

/// A section whose prose ranks first keeps its best code block too.
#[test]
fn a_section_keeps_its_best_prose_and_its_best_code() {
    let ranked = vec![
        entry(1, "Signing", 0.9),
        coded(1, "Signing", 0.8),
        entry(1, "Signing", 0.7),
        coded(1, "Signing", 0.6),
        coded(2, "Usage", 0.5),
    ];

    assert_eq!(
        kept(&rank::collapse_sections(ranked, 1)),
        [(1, "Signing", 0.9), (1, "Signing", 0.8), (2, "Usage", 0.5)]
    );
}

#[test]
fn same_title_in_two_documents_is_two_sections() {
    let ranked = vec![entry(1, "Usage", 0.9), entry(2, "Usage", 0.8), entry(1, "Usage", 0.7)];

    assert_eq!(
        kept(&rank::collapse_sections(ranked, 1)),
        [(1, "Usage", 0.9), (2, "Usage", 0.8)]
    );
}

#[test]
fn a_title_of_ten_thousand_characters_does_not_panic() {
    let title = "x".repeat(10_000);
    let ranked = vec![entry(1, &title, 0.9), entry(1, &title, 0.8)];

    assert_eq!(rank::collapse_sections(ranked, 1).len(), 1);
}

#[laravel::test]
async fn collapse_frees_budget_for_other_sections(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    let mut near = axis(0);
    near[1] = 1.0;
    let salt = [
        "Salt the hash.",
        "salt = random()",
        "hash(salt + key)",
        "Keep the salt.",
    ];
    let others = ["Tokens", "Expiry", "Signing", "Keys", "Rotation"];
    seed(
        salt.iter()
            .map(|content| ("The Salt", *content, None, axis(0)))
            .chain(others.iter().map(|title| (*title, *title, None, near.clone())))
            .collect(),
    )
    .await?;
    db::query!("UPDATE snippets SET token_count = CASE WHEN title = 'The Salt' THEN 1000 ELSE 600 END")
        .statement()
        .await?;
    let asked = request("salt", None);

    let without = tuned(&asked, &with(&[("per_section", "0")])).await?;
    let collapsed = tuned(&asked, &Retrieval::current()).await?;

    assert_eq!(
        without.iter().filter(|title| *title == "The Salt").count(),
        4,
        "{without:?}"
    );
    assert_eq!(
        collapsed.iter().filter(|title| *title == "The Salt").count(),
        1,
        "{collapsed:?}"
    );
    assert!(collapsed.len() >= 5, "{collapsed:?}");
    Ok(())
}

#[test]
fn history_paths() {
    for path in [
        "CHANGES.rst",
        "CHANGELOG.md",
        "docs/changelog.md",
        "HISTORY.md",
        "docs/releases/5.0.txt",
        "NEWS",
        "docs/whatsnew/3.12.rst",
        "RELEASE-NOTES.md",
    ] {
        assert!(is_history(path), "{path}");
    }
    for path in [
        "docs/changes-to-the-api-guide.md",
        "src/history_view.rs",
        "docs/serializer.rst",
        "docs/releasing.md",
    ] {
        assert!(!is_history(path), "{path}");
    }
}

#[test]
fn version_queries() {
    for query in [
        "what changed in 2.0",
        "breaking changes in v3",
        "how do I migrate to 4",
        "release notes",
        "deprecated since 1.9",
        "What's new in Flask",
        "Upgrading",
        "does it run on python 3.12",
        "Which release of picocolors added the bright color variants?",
        "When was soft_unicode removed from MarkupSafe?",
        "Is Django switching to calendar versioning?",
        "Commander 15 is ESM only; how can a CommonJS project keep using it?",
        "the v3 api",
    ] {
        assert!(rank::is_version_query(query), "{query}");
    }
    for query in [
        "how do I sign a value",
        "what is a salt",
        "immigration forms",
        "html5lib",
        "",
    ] {
        assert!(!rank::is_version_query(query), "{query}");
    }
}

fn in_file(path: &str, title: &str) -> Ranked {
    let mut entry = entry(1, title, 0.5);
    entry.snippet.source_file = path.to_owned();
    entry
}

fn ordered(ranked: Vec<Ranked>, query: &str, tuning: &Retrieval) -> Vec<String> {
    rank::order(ranked, query, None, tuning)
        .into_iter()
        .map(|entry| entry.snippet.title)
        .collect()
}

#[laravel::test]
async fn history_sinks_for_ordinary_questions(_app: Application) -> laravel::Result<()> {
    let ranked = || {
        vec![
            in_file("CHANGES.rst", "Version 2.0"),
            in_file("docs/signing.rst", "Signing"),
        ]
    };
    let halved = with(&[("history_weight", "0.5")]);

    assert_eq!(
        ordered(ranked(), "how do I sign a value", &halved),
        ["Signing", "Version 2.0"]
    );
    assert_eq!(
        ordered(ranked(), "what changed in 2.0", &halved),
        ["Version 2.0", "Signing"]
    );
    assert_eq!(
        ordered(ranked(), "how do I sign a value", &with(&[("history_weight", "1")])),
        ["Version 2.0", "Signing"]
    );
    Ok(())
}

#[laravel::test]
async fn heading_changelog_in_a_guide_is_not_history(_app: Application) -> laravel::Result<()> {
    let ranked = vec![
        in_file("docs/guide.md", "Changelog"),
        in_file("docs/guide.md", "Signing"),
    ];

    assert_eq!(
        ordered(ranked, "how do I sign a value", &with(&[("history_weight", "0.5")])),
        ["Changelog", "Signing"]
    );
    Ok(())
}

#[laravel::test]
async fn history_is_never_filtered(_app: Application) -> laravel::Result<()> {
    let _http = fake_query_embeddings();
    seed(vec![("Version 2.0", "Signing now rotates keys.", None, axis(0))]).await?;
    db::query!("UPDATE documents SET path = 'CHANGES.md'")
        .statement()
        .await?;

    assert_eq!(
        tuned(&request("signing", None), &with(&[("history_weight", "0")])).await?,
        ["Version 2.0"]
    );
    Ok(())
}

#[test]
fn title_overlap_counts_shared_words() {
    let query = "sign a value with a salt";

    assert_eq!(rank::title_overlap(query, "The Salt"), 0.5);
    assert_eq!(rank::title_overlap(query, "Tokens"), 0.0);
    assert_eq!(rank::title_overlap(query, ""), 0.0);
    assert_eq!(rank::title_overlap(query, "A b"), 0.0);
    assert_eq!(rank::title_overlap("rotate the salts", "Salt, salt: SALT"), 1.0);
    assert_eq!(rank::title_overlap("salt", &"salt ".repeat(10_000)), 1.0);
}

fn tied() -> Vec<Ranked> {
    vec![in_file("docs/guide.md", "Tokens"), in_file("docs/guide.md", "The Salt")]
}

#[laravel::test]
async fn title_boost_orders_ties(_app: Application) -> laravel::Result<()> {
    assert_eq!(
        ordered(tied(), "sign a value with a salt", &with(&[("title_boost", "0.01")])),
        ["The Salt", "Tokens"]
    );
    Ok(())
}

#[laravel::test]
async fn zero_boost_changes_nothing(_app: Application) -> laravel::Result<()> {
    assert_eq!(
        ordered(tied(), "sign a value with a salt", &with(&[("title_boost", "0")])),
        ["Tokens", "The Salt"]
    );
    Ok(())
}

fn ranked(title: &str, language: Option<&str>, score: f64) -> Ranked {
    Ranked {
        snippet: ContextSnippet {
            kind: "code".to_owned(),
            title: title.to_owned(),
            description: String::new(),
            language: language.map(str::to_owned),
            code: Some(String::new()),
            content: String::new(),
            source_url: String::new(),
            token_count: 10,
            page_title: None,
            source_file: "docs/guide.md".to_owned(),
        },
        document_id: 1,
        score,
    }
}

/// An additive 0.02 put a requested-language snippet ranked 100th above a first place.
#[laravel::test]
async fn a_rank_one_snippet_beats_a_rank_hundred_snippet_in_the_asked_language(
    _app: Application,
) -> laravel::Result<()> {
    let first = |rows| -> String {
        rank::order(rows, "routes", Some("Python"), &Retrieval::current())
            .remove(0)
            .snippet
            .title
    };

    assert_eq!(
        first(vec![
            ranked("rank 1", Some("rust"), 1.0 / 61.0),
            ranked("rank 100", Some("python"), 1.0 / 160.0),
        ]),
        "rank 1"
    );
    assert_eq!(
        first(vec![
            ranked("rank 1", Some("rust"), 1.0 / 61.0),
            ranked("close behind", Some("python"), 0.91 / 61.0),
        ]),
        "close behind"
    );
    Ok(())
}
