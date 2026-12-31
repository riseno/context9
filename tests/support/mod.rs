#![allow(dead_code, reason = "each test file uses some of these")]

pub mod git;
pub mod isolated;
pub mod logs;
pub mod resolve;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use app::catalogue::counters;
use app::feeds::Limits;
use app::ingest::git::docs_digest;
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
    fake_embeddings_of(768)
}

/// Answers every embeddings request with one `dimensions`-long vector per input.
pub fn fake_embeddings_of(dimensions: usize) -> HttpFake {
    client::fake().with("*/embeddings", move |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": vec![0.1; dimensions] }))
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
    seed_library("/acme/demo").await
}

/// An active library serving one code and one info snippet about routing, titled `Demo`.
pub async fn seed_library(slug: &str) -> laravel::Result<()> {
    let library = create!(Library::factory() {
        slug,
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

/// An active `/acme/big` serving `count` info sections about routing, `bytes` of content each.
pub async fn seed_sections(count: i32, bytes: usize) -> laravel::Result<()> {
    let library = create!(Library::factory() { slug: "/acme/big", state: LibraryState::Active }).await?;
    let version = create!(LibraryVersion::factory() {
        library: &library,
        state: VersionState::Finalized,
        generation: 1,
    })
    .await?;
    let document = create!(Document::factory() { library_version: &version, generation: 1 }).await?;
    for section in 0..count {
        let content = format!("{:x<bytes$}", format!("routing {section} "));
        create!(Snippet::factory() {
            library_version: &version,
            document: &document,
            generation: 1,
            kind: SnippetKind::Info,
            title: format!("Routing {section}"),
            token_count: i32::try_from(bytes / 4).expect("a small section"),
            content,
            position: section,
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

/// A local embeddings server that answers each request after 1.2 seconds, one 768-dimensional
/// vector per input, as a CPU server busy with other batches does.
pub struct SlowEmbeddings {
    pub port: u16,
    open: AtomicUsize,
    most_open: AtomicUsize,
    requests: AtomicUsize,
}

impl SlowEmbeddings {
    pub const DELAY: Duration = Duration::from_millis(1200);

    /// The most requests it held at once.
    pub fn most_at_once(&self) -> usize {
        self.most_open.load(Ordering::SeqCst)
    }

    /// The requests it has taken.
    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }

    fn answer(&self, stream: TcpStream) {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let now = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_open.fetch_max(now, Ordering::SeqCst);
        let mut reader = BufReader::new(&stream);
        let mut length = 0;
        let mut line = String::new();
        while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
            line.clear();
        }
        let mut body = vec![0; length];
        let _ = reader.read_exact(&mut body);
        let inputs = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|body| body["input"].as_array().map(Vec::len))
            .unwrap_or(0);
        std::thread::sleep(Self::DELAY);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": vec![0.1; 768] }))
            .collect();
        let body = json!({ "data": data }).to_string();
        self.open.fetch_sub(1, Ordering::SeqCst);
        let _ = write!(
            &stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
    }
}

pub fn slow_embeddings() -> &'static SlowEmbeddings {
    static SERVER: OnceLock<SlowEmbeddings> = OnceLock::new();
    SERVER.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                std::thread::spawn(move || slow_embeddings().answer(stream));
            }
        });
        SlowEmbeddings {
            port,
            open: AtomicUsize::new(0),
            most_open: AtomicUsize::new(0),
            requests: AtomicUsize::new(0),
        }
    })
}

/// An app that refuses loopback and private hosts, as production does.
pub fn remote_only() -> Application {
    app::testing::configure()
        .with_env("INGEST_ALLOW_LOCAL", "false")
        .create()
}

/// An app whose queue is the `jobs` table, so a test can read what was queued.
pub fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

/// The queue of each row in `jobs`, oldest first.
pub async fn queued_on() -> laravel::Result<Vec<String>> {
    laravel::db::query!("SELECT queue FROM jobs ORDER BY id")
        .select_as::<String>()
        .await
}

/// A unit vector along `index`: cosine distance 0 to itself and 1 to every other axis.
pub fn axis(index: usize) -> Vec<f32> {
    let mut vector = vec![0.0; 768];
    vector[index] = 1.0;
    vector
}

/// Embeds every query as `axis(0)`.
pub fn fake_query_embeddings() -> HttpFake {
    client::fake().with("*/embeddings", |request: &Request| {
        let inputs = request.data()["input"].as_array().map_or(0, Vec::len);
        let data: Vec<Value> = (0..inputs)
            .map(|index| json!({ "index": index, "embedding": axis(0) }))
            .collect();
        json!({ "data": data })
    })
}

/// A file of the repository, by its path from the root.
pub fn read(path: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// An active library of the GitHub repository its slug names.
pub async fn github_library(slug: &str, state: LibraryState) -> laravel::Result<Library> {
    create!(Library::factory() {
        slug,
        repo_url: format!("https://github.com{slug}"),
        state,
    })
    .await
}

/// The version as the database holds it now.
pub async fn reload(version: &LibraryVersion) -> laravel::Result<LibraryVersion> {
    LibraryVersion::find_or_fail(version.id).await
}

/// Today's count of `name`; 0 when nothing was counted.
pub async fn counted(name: &str) -> laravel::Result<u64> {
    Ok(counters::day(laravel::time::today())
        .await?
        .get(name)
        .copied()
        .unwrap_or(0))
}

/// The documentation id of a root tree whose `docs` directory is `tree`.
pub fn docs_oid_of_tree(tree: &str) -> String {
    docs_digest("unused", [("docs", "tree", tree)])
}

/// A feed pull's limits, wide enough that a fixture meets none.
pub const LIMITS: Limits = Limits {
    max_events: 1000,
    max_bytes: 1_000_000,
    max_seconds: 30,
};
