use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use laravel_ai::{AiServiceProvider, Embedder, Input};
use serde_json::{Value, json};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(AiServiceProvider);
        })
        .create()
}

/// Answers each input with a vector whose components all equal the input's length, listed in
/// reverse so the client has to order them by `index`.
fn embeddings(dimensions: usize) -> impl Fn(&Request) -> Value + Send + Sync + 'static {
    move |request: &Request| {
        let inputs = request.data()["input"].as_array().cloned().unwrap_or_default();
        let mut data: Vec<Value> = inputs
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let length = text.as_str().unwrap_or_default().len() as f32;
                json!({ "object": "embedding", "index": index, "embedding": vec![length; dimensions] })
            })
            .collect();
        data.reverse();
        json!({ "object": "list", "model": "nomic-embed-text", "data": data })
    }
}

#[laravel::test(app = create)]
async fn prefixes_documents_and_queries_differently(app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));
    let embedder = app.resolve::<Embedder>().await;

    embedder.embed(&["routing".to_owned()], Input::Document).await?;
    embedder.embed(&["routing".to_owned()], Input::Query).await?;

    http.assert_sent(|request| request.data()["input"][0] == "search_document: routing");
    http.assert_sent(|request| request.data()["input"][0] == "search_query: routing");
    http.assert_sent(|request| request.data()["model"] == "nomic-embed-text");
    http.assert_sent(|request| request.url() == "http://127.0.0.1:11434/v1/embeddings");
    Ok(())
}

#[laravel::test(app = create)]
async fn batches_by_batch_size_and_keeps_order(app: Application) -> laravel::Result<()> {
    let http = client::fake().with("*/embeddings", embeddings(768));
    let embedder = app.resolve::<Embedder>().await;
    let texts: Vec<String> = (1..=70).map(|length| "x".repeat(length)).collect();

    let vectors = embedder.embed(&texts, Input::Document).await?;

    http.assert_sent_count(3);
    assert_eq!(vectors.len(), 70);
    let prefix = "search_document: ".len();
    for (i, vector) in vectors.iter().enumerate() {
        assert_eq!(vector.len(), 768);
        assert_eq!(vector[0], (prefix + i + 1) as f32);
    }
    Ok(())
}

#[laravel::test(app = create)]
async fn rejects_wrong_dimension(app: Application) {
    let _http = client::fake().with("*/embeddings", embeddings(3));
    let embedder = app.resolve::<Embedder>().await;

    let error = embedder
        .embed(&["routing".to_owned()], Input::Query)
        .await
        .expect_err("3 dimensions");
    assert!(error.to_string().contains("768"), "{error}");
}

#[laravel::test(app = create)]
async fn retries_then_succeeds(app: Application) -> laravel::Result<()> {
    let one = json!({ "data": [{ "index": 0, "embedding": vec![0.5; 768] }] });
    let http = client::fake().with("*/embeddings", client::sequence().push(500).push(one));
    let embedder = app.resolve::<Embedder>().await;

    let vectors = embedder.embed(&["routing".to_owned()], Input::Query).await?;

    http.assert_sent_count(2);
    assert_eq!(vectors, vec![vec![0.5; 768]]);
    Ok(())
}

/// Needs the compose server and model: `scripts/pull-embedding-model.sh`, then
/// `cargo test -p laravel-ai -- --ignored`.
#[laravel::test(app = create)]
#[ignore]
async fn live_embedding_has_768_dimensions(app: Application) -> laravel::Result<()> {
    let embedder = app.resolve::<Embedder>().await;

    let vectors = embedder
        .embed(
            &["How do I define a route?".to_owned(), "Middleware".to_owned()],
            Input::Document,
        )
        .await?;

    assert_eq!(vectors.len(), 2);
    assert!(vectors.iter().all(|vector| vector.len() == 768));
    assert_ne!(vectors[0], vectors[1]);
    Ok(())
}
