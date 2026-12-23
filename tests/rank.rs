use app::config::retrieval::Retrieval;
use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use app::retrieval::{self, ContextOutcome, ContextRequest, DEFAULT_TOKEN_BUDGET};
use laravel::db::Vector;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// A unit vector along `index`: cosine distance 0 to itself and 1 to every other axis.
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
        ContextOutcome::NotFound => panic!("/acme/demo not found"),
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
        tuned(&request("routes", Some("Python")), &with(&[("language_boost", "0")])).await?,
        ["rust", "python"]
    );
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
        ("candidates", "0"),
        ("candidates", "1.5"),
    ] {
        assert!(tuning.set(key, value).is_err(), "{key}={value}");
    }
    Ok(())
}
