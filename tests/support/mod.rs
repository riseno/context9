#![allow(dead_code, reason = "each test file uses some of these")]

pub mod git;
pub mod rerank;
pub mod resolve;

use std::sync::OnceLock;

use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, VersionState};
use laravel::db::Vector;
use laravel::http::client::{self, HttpFake, Request};
use laravel::model::create;
use laravel::testing::prelude::Application;
use serde_json::{Value, json};

pub const MIT: &str =
    "MIT License\n\nPermission is hereby granted, free of charge, to any person obtaining a copy\nof this software...";

/// Answers every embeddings request with one 768-dimensional vector per input.
pub fn fake_embeddings() -> HttpFake {
    client::fake().with("*/embeddings", |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": vec![0.1; 768] }))
            .collect();
        json!({ "data": data })
    })
}

/// An app answering with every snippet of a section: the demo's code and prose share theirs.
pub fn every_snippet() -> Application {
    app::testing::configure()
        .with_env("RETRIEVAL_PER_SECTION", "0")
        .create()
}

/// An active `/acme/demo` serving one code and one info snippet about routing.
pub async fn seed_demo() -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug: "/acme/demo",
        title: "Demo",
        default_branch: "main",
        stars: 120,
        trust_score: 8.0,
        state: LibraryState::Active,
    })
    .await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
        total_snippets: 2,
        indexed_at: laravel::now(),
    })
    .await?;
    let document = create!(Document::factory() {
        library_version: &version,
        generation: 1,
        path: "docs/routing.md",
        title: "Routing",
    })
    .await?;
    for (kind, content, language) in [
        (SnippetKind::Code, "route.get(\"/\", home);", Some("rust")),
        (SnippetKind::Info, "Routing maps paths to handlers in your app.", None),
    ] {
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 1,
            kind,
            title: "Routing",
            description: "Define a route.",
            language: language.map(str::to_owned),
            code: (kind == SnippetKind::Code).then(|| content.to_owned()),
            content,
            source_url: "https://github.com/acme/demo/blob/abc/docs/routing.md#routing",
            embedding: Vector::from(vec![0.1; 768]),
        })
        .await?;
    }
    Ok(())
}

/// `len` deterministic pseudo-random characters from a 64-character alphabet, which zlib can't
/// shrink much, so a repository of them transfers about as many bytes as it holds.
pub fn noise(len: usize) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            char::from(alphabet[(state >> 58) as usize])
        })
        .collect()
}

/// The port of a local server that accepts connections and never answers.
pub fn stuck_server() -> u16 {
    static PORT: OnceLock<u16> = OnceLock::new();
    *PORT.get_or_init(|| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let held: Vec<_> = listener.incoming().collect();
            drop(held);
        });
        port
    })
}
