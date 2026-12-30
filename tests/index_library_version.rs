mod support;

use app::ingest::pipeline;
use app::models::{Document, IndexRun, Library, LibraryState, LibraryVersion, Snippet, VersionState};
use app::workflows::IndexLibraryVersion;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use support::git::Repo;
use support::{MIT, fake_embeddings};

fn docs_repo() -> Repo {
    Repo::new(&[
        (
            "README.md",
            "# Demo\n\n[![CI](https://example.com/badge.svg)](https://example.com)\n\n* [Routing](docs/routing.md)\n\n[Demo](https://example.com) is a library for routing docs.\n",
        ),
        (
            "docs/routing.md",
            "# Routing\n\nDefine routes with closures and handlers in your app.\n\n```rust\nroute.get(\"/\", home);\n```\n",
        ),
        (
            "docs/tricky.md",
            "# Tricky\n\nBraces {x}, 'quotes', \"double\" and a NUL \u{0} in prose.\n\n```js\nconst a = { b: '}' };\n```\n",
        ),
        ("LICENSE", MIT),
    ])
}

async fn version_for(url: &str) -> laravel::Result<LibraryVersion> {
    let library = create!(Library {
        slug: "/acme/demo",
        title: "demo",
        description: "",
        repo_url: url
    })
    .await?;
    create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await
}

async fn count(version_id: u64, generation: i32) -> laravel::Result<i64> {
    let snippets = Snippet::query()
        .filter(Snippet::library_version_id.eq(version_id) & Snippet::generation.eq(generation))
        .count()
        .await?;
    Ok(snippets as i64)
}

#[laravel::test]
async fn indexes_a_repo_end_to_end(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.state, VersionState::Finalized);
    assert_eq!(version.generation, 1);
    assert_eq!(version.commit_sha.as_deref(), Some(repo.head().as_str()));
    let snippets = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    assert!(snippets.len() >= 4, "{} snippets", snippets.len());
    assert_eq!(version.total_snippets, snippets.len() as i64);
    assert!(
        snippets
            .iter()
            .all(|snippet| snippet.embedding.is_some() && snippet.generation == 1)
    );
    let routing = format!("/blob/{}/docs/routing.md#routing", repo.head());
    assert!(snippets.iter().any(|snippet| snippet.source_url.ends_with(&routing)));
    assert!(snippets.iter().any(|snippet| snippet.content.contains("{ b: '}' }")));

    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.state, LibraryState::Active);
    assert_eq!(library.license.as_deref(), Some("MIT"));
    assert_eq!(
        library.description,
        "[Demo](https://example.com) is a library for routing docs."
    );
    assert_eq!(library.default_branch.as_deref(), Some("main"));
    app.assert_database_has(
        "index_runs",
        json!({ "library_version_id": version.id, "stage": "finalized" }),
    )
    .await;
    let run = IndexRun::first_where(IndexRun::library_version_id.eq(version.id))
        .await?
        .expect("run");
    assert_eq!(run.stats.expect("stats")["warnings"], json!([]));
    Ok(())
}

#[laravel::test]
async fn reindex_swaps_generations_atomically(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_for(&repo.url()).await?;
    let index = || IndexLibraryVersion::forced(version.id);
    app.workflow(index()).await.assert_completed();
    let served = count(version.id, 1).await?;

    // Staged and embedded but not finalized: readers still get generation 1.
    app.workflow(index()).with_step("finalize", ()).await.assert_completed();
    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.generation, 1);
    assert_eq!(count(version.id, 1).await?, served);
    assert_eq!(count(version.id, 2).await?, served);

    app.workflow(index()).await.assert_completed();
    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.generation, 2);
    assert_eq!(count(version.id, 1).await?, 0);
    assert_eq!(count(version.id, 2).await?, served);
    Ok(())
}

#[laravel::test]
async fn failed_clone_keeps_previous_generation(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_for(&repo.url()).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let served = count(version.id, 1).await?;
    let mut library = Library::find_or_fail(version.library_id).await?;
    update!(library {
        repo_url: format!("{}-missing", repo.url())
    })
    .await?;

    let run = app.workflow(IndexLibraryVersion::new(version.id)).await;
    run.assert_retrying("fetch and parse");
    for _ in 0..2 {
        app.travel(2.minutes());
        run.advance().await;
    }
    run.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.state, VersionState::Error);
    assert!(version.error.is_some_and(|error| error.contains("missing")));
    assert_eq!(version.generation, 1);
    assert_eq!(count(version.id, 1).await?, served);
    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Active
    );
    Ok(())
}

#[laravel::test]
async fn repo_without_docs_errors(app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[("src/main.rs", "fn main() {}\n")]);
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.state, VersionState::Error);
    assert_eq!(version.error.as_deref(), Some("no documentation files found"));
    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Queued
    );
    app.assert_database_has(
        "index_runs",
        json!({ "library_version_id": version.id, "stage": "failed" }),
    )
    .await;
    Ok(())
}

#[laravel::test]
async fn repo_without_snippets_errors(app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[("README.md", "# Demo\n\nShort.\n"), ("docs/a.md", "# A\n## B\n")]);
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.error.as_deref(), Some("no documentation snippets found"));
    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Queued
    );
    app.assert_database_empty("documents").await;
    Ok(())
}

#[laravel::test]
async fn oversized_code_block_is_cut_to_fit(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    // About 957 KB of distinct hash-like words: Postgres can't hold their tsvector in 1 MB.
    let words: Vec<String> = (1..=29_000u128)
        .map(|i| format!("{:032x}", i.wrapping_mul(0x9e37_79b9_7f4a_7c15_f39c_c060_5ced_c835)))
        .collect();
    let repo = Repo::new(&[(
        "docs/hashes.md",
        &format!("# Hashes\n\n```\n{}\n```\n", words.join(" ")),
    )]);
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let snippets = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    assert_eq!(snippets.len(), 1);
    assert!(
        snippets[0].content.len() <= 16_000,
        "{} bytes",
        snippets[0].content.len()
    );
    assert!(snippets[0].token_count <= 4000);
    Ok(())
}

#[laravel::test]
async fn commit_sha_changes_only_when_a_run_finalizes(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_for(&repo.url()).await?;
    let index = || IndexLibraryVersion::new(version.id);

    app.workflow(index()).with_step("finalize", ()).await.assert_completed();
    assert_eq!(LibraryVersion::find_or_fail(version.id).await?.commit_sha, None);

    app.workflow(index()).await.assert_completed();
    assert_eq!(
        LibraryVersion::find_or_fail(version.id).await?.commit_sha,
        Some(repo.head())
    );
    Ok(())
}

#[laravel::test]
async fn library_add_command_creates_rows_and_starts_workflow(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();

    app.command(&format!("library:add Acme/Demo --sync --url {}", repo.url()))
        .await
        .assert_successful();

    let library = Library::first_where(Library::slug.eq("/acme/demo"))
        .await?
        .expect("library");
    assert_eq!(library.title, "Demo");
    assert_eq!(library.state, LibraryState::Active);
    let version = LibraryVersion::first_where(LibraryVersion::library_id.eq(library.id))
        .await?
        .expect("version");
    assert_eq!(version.state, VersionState::Finalized);
    assert!(version.is_default);

    app.command("library:add acme/demo").await.assert_failed();
    app.command("library:remove /acme/demo").await.assert_successful();
    app.assert_database_empty("libraries").await;
    Ok(())
}

#[laravel::test]
async fn source_urls_are_percent_encoded(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        (
            "docs/getting started.md",
            "# Getting started\n\nInstall the package and configure the router for your app.\n",
        ),
        (
            "docs/c#.md",
            "# C sharp\n\nThe C# client wraps the same API with typed requests.\n",
        ),
    ]);
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let urls: Vec<String> = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?
        .into_iter()
        .map(|snippet| snippet.source_url)
        .collect();
    let head = repo.head();
    assert!(
        urls.iter()
            .any(|url| url.ends_with(&format!("/blob/{head}/docs/getting%20started.md#getting-started"))),
        "{urls:?}"
    );
    assert!(
        urls.iter()
            .any(|url| url.ends_with(&format!("/blob/{head}/docs/c%23.md#c-sharp"))),
        "{urls:?}"
    );
    Ok(())
}

#[laravel::test]
async fn mdx_and_notebooks_are_indexed(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let notebook = r##"{"cells":[{"cell_type":"markdown","source":"# Notebook\n\nLoad the client before you call the API."},{"cell_type":"code","source":"client = Client()"}]}"##;
    let repo = Repo::new(&[
        (
            "docs/a.mdx",
            "import { Note } from '@x/ui'\n\n# A\n\n<Note>Configure the router before you add any routes.</Note>\n",
        ),
        ("examples/n.ipynb", notebook),
    ]);
    let version = version_for(&repo.url()).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    app.assert_database_has("documents", json!({ "path": "docs/a.mdx", "kind": "mdx" }))
        .await;
    app.assert_database_has("documents", json!({ "path": "examples/n.ipynb", "kind": "ipynb" }))
        .await;
    Ok(())
}

#[laravel::test]
async fn include_markers_carry_the_real_code(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        (
            "docs/en/docs/first.md",
            "# First steps\n\nCreate the app and run it with the server.\n\n{* ../../../docs_src/first/app.py hl[3] *}\n\n{* ../../../docs_src/gone.py *}\n\nThen call it:\n\n```python\n--8<-- \"docs_src/first/call.py\"\n```\n\n--8<-- \"docs_src/gone.md\"\n",
        ),
        ("docs_src/first/app.py", "app = FastAPI()  # the real app\n"),
        ("docs_src/first/call.py", "client.get('/')  # the real call\n"),
    ]);

    let (version, _) = index_and_get_run(&app, &repo).await?;

    let snippets = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id))
        .get()
        .await?;
    let text: String = snippets
        .iter()
        .map(|snippet| format!("{}\n{}\n", snippet.code.as_deref().unwrap_or_default(), snippet.content))
        .collect();
    assert!(text.contains("app = FastAPI()  # the real app"), "{text}");
    assert!(text.contains("client.get('/')  # the real call"), "{text}");
    assert!(
        !text.contains("{*") && !text.contains("--8<--") && !text.contains("gone"),
        "{text}"
    );
    Ok(())
}

async fn index_and_get_run(app: &Application, repo: &Repo) -> laravel::Result<(LibraryVersion, IndexRun)> {
    let version = version_for(&repo.url()).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let run = IndexRun::first_where(IndexRun::library_version_id.eq(version.id))
        .await?
        .expect("run");
    Ok((LibraryVersion::find_or_fail(version.id).await?, run))
}

fn warnings(run: &IndexRun) -> Vec<String> {
    serde_json::from_value(run.stats.clone().expect("stats")["warnings"].clone()).expect("warnings")
}

#[laravel::test]
async fn config_filters_and_overrides_metadata(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let config = r#"{"projectTitle":"Demo Kit","folders":["docs"],"excludeFolders":["docs/internal"]}"#;
    let repo = Repo::new(&[
        ("context9.json", config),
        ("README.md", "# Demo\n\nThe README is outside the configured folders.\n"),
        ("docs/a.md", "# A\n\nConfigured documentation about routing requests.\n"),
        (
            "docs/internal/x.md",
            "# Internal\n\nNotes the owner excluded from indexing.\n",
        ),
    ]);

    let (version, _) = index_and_get_run(&app, &repo).await?;

    app.assert_database_has("documents", json!({ "path": "docs/a.md" }))
        .await;
    app.assert_database_missing("documents", json!({ "path": "README.md" }))
        .await;
    app.assert_database_missing("documents", json!({ "path": "docs/internal/x.md" }))
        .await;
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.title, "Demo Kit");
    let stored = library.config.expect("config");
    assert_eq!(stored["projectTitle"], "Demo Kit");
    assert_eq!(stored["folders"], json!(["docs"]));
    Ok(())
}

#[laravel::test]
async fn config_warnings_reach_index_runs(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        ("context9.json", "{ not json"),
        (
            "docs/a.md",
            "# A\n\nDocumentation that still indexes with a broken config.\n",
        ),
    ]);

    let (version, run) = index_and_get_run(&app, &repo).await?;

    assert_eq!(version.state, VersionState::Finalized);
    let warnings = warnings(&run);
    assert!(warnings.iter().any(|w| w.contains("context9.json")), "{warnings:?}");
    Ok(())
}

#[laravel::test]
async fn config_symlink_is_not_followed(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::with_symlinks(
        &[("docs/a.md", "# A\n\nDocumentation next to a hostile config symlink.\n")],
        &[("context9.json", "/dev/zero")],
    );
    let started = std::time::Instant::now();

    let (version, run) = index_and_get_run(&app, &repo).await?;

    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(version.state, VersionState::Finalized);
    let warnings = warnings(&run);
    assert!(warnings.iter().any(|w| w.contains("context9.json")), "{warnings:?}");
    Ok(())
}

/// Indexes `version` from `repo`, pointing its library at the repo first.
async fn index_from(app: &Application, version: &LibraryVersion, repo: &Repo) -> laravel::Result<()> {
    let mut library = Library::find_or_fail(version.library_id).await?;
    update!(library { repo_url: repo.url() }).await?;
    app.workflow(IndexLibraryVersion::new(version.id)).await;
    Ok(())
}

fn repo_with_config(config: &str) -> Repo {
    Repo::new(&[
        ("context9.json", config),
        (
            "docs/a.md",
            "# A\n\nDocumentation about routing requests to handlers.\n",
        ),
    ])
}

#[laravel::test]
async fn disallow_removes_content_and_survives_reindex(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_for(&repo.url()).await?;
    index_from(&app, &version, &repo).await?;
    assert!(count(version.id, 1).await? > 0);

    let disallowed = repo_with_config(r#"{"disallow": true}"#);
    for _ in 0..2 {
        index_from(&app, &version, &disallowed).await?;
        let version = LibraryVersion::find_or_fail(version.id).await?;
        assert_eq!(version.error.as_deref(), Some("library disallowed by its owner"));
        assert_eq!(
            Library::find_or_fail(version.library_id).await?.state,
            LibraryState::Disallowed
        );
        app.assert_database_empty("documents").await;
    }
    Ok(())
}

#[laravel::test]
async fn a_broken_config_keeps_a_disallow(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let version = version_for("unused").await?;
    index_from(&app, &version, &repo_with_config(r#"{"disallow": true}"#)).await?;

    index_from(&app, &version, &repo_with_config("{ not json")).await?;

    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Disallowed
    );
    app.assert_database_empty("documents").await;
    Ok(())
}

#[laravel::test]
async fn disallow_removed_brings_the_library_back(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let version = version_for("unused").await?;
    index_from(&app, &version, &repo_with_config(r#"{"disallow": true}"#)).await?;
    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Disallowed
    );

    index_from(&app, &version, &repo_with_config("{}")).await?;
    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Active
    );
    assert!(count(version.id, 1).await? > 0);
    Ok(())
}

#[laravel::test]
async fn redirect_sets_state_and_target(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let version = version_for("unused").await?;

    index_from(&app, &version, &repo_with_config(r#"{"redirect": "Acme/Other"}"#)).await?;

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.error.as_deref(), Some("library moved to /acme/other"));
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.state, LibraryState::Redirect);
    assert_eq!(library.redirect_to.as_deref(), Some("/acme/other"));
    app.assert_database_empty("documents").await;

    index_from(&app, &version, &repo_with_config("{}")).await?;
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.state, LibraryState::Active);
    assert_eq!(library.redirect_to, None);
    Ok(())
}

#[laravel::test]
async fn invalid_or_self_redirect_is_a_warning_and_indexes(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    for redirect in ["/acme/demo", "nonsense", "/a/b/c"] {
        let repo = repo_with_config(&format!(r#"{{"redirect": "{redirect}"}}"#));
        let (version, run) = index_and_get_run(&app, &repo).await?;

        assert_eq!(version.state, VersionState::Finalized, "{redirect}");
        let library = Library::find_or_fail(version.library_id).await?;
        assert_eq!(library.state, LibraryState::Active);
        assert!(warnings(&run).iter().any(|w| w.contains("redirect")), "{redirect}");
        library.delete().await?;
    }
    Ok(())
}

#[laravel::test]
async fn finalize_keeps_disallowed_state(_app: Application) -> laravel::Result<()> {
    let version = version_for("unused").await?;
    let mut library = Library::find_or_fail(version.library_id).await?;
    // By the owner: a disallow by anyone else ends the run instead.
    update!(library {
        state: LibraryState::Disallowed,
        config: Some(json!({ "disallow": true }))
    })
    .await?;

    let staged = pipeline::Staged {
        generation: 1,
        ..pipeline::Staged::default()
    };
    pipeline::finalize(version.id, &staged).await?;

    assert_eq!(
        Library::find_or_fail(version.library_id).await?.state,
        LibraryState::Disallowed
    );
    Ok(())
}

#[laravel::test]
async fn rules_are_screened_and_stored(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let mut rules: Vec<String> = (0..23).map(|i| format!("Rule {i}")).collect();
    rules.insert(0, format!("  Use the v2 API{}\u{7}  ", "!".repeat(900)));
    rules.insert(1, "Never\u{0} call the v1 endpoints".to_owned());
    rules.insert(2, "   ".to_owned());
    let config = serde_json::to_string(&json!({ "rules": rules }))?;

    let (version, _) = index_and_get_run(&app, &repo_with_config(&config)).await?;

    let library = Library::find_or_fail(version.library_id).await?;
    let stored: Vec<String> = serde_json::from_value(library.rules.expect("rules"))?;
    assert_eq!(stored.len(), 20);
    assert!(stored[0].starts_with("Use the v2 API!"));
    assert!((490..=500).contains(&stored[0].chars().count()), "{}", stored[0].len());
    assert_eq!(stored[1], "Never call the v1 endpoints");
    assert_eq!(stored[2], "Rule 0");
    assert!(stored.iter().all(|rule| !rule.chars().any(char::is_control)));
    Ok(())
}

async fn documents(version_id: u64) -> laravel::Result<Vec<(String, String)>> {
    let mut documents: Vec<(String, String)> = Document::query()
        .filter(Document::library_version_id.eq(version_id))
        .get()
        .await?
        .into_iter()
        .map(|document| (document.path, document.kind))
        .collect();
    documents.sort();
    Ok(documents)
}

fn pairs(items: &[(&str, &str)]) -> Vec<(String, String)> {
    items
        .iter()
        .map(|(path, kind)| ((*path).to_owned(), (*kind).to_owned()))
        .collect()
}

#[laravel::test]
async fn docs_less_repo_falls_back_to_readme_and_examples(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let big = "x = 1\n".repeat(12_000);
    let repo = Repo::new(&[
        (
            "README.md",
            "# Demo\n\nDemo is a small library that shows the README fallback at work.\n",
        ),
        ("examples/basic.rs", "fn main() {\n    demo::run();\n}\n"),
        ("examples/big.py", big.as_str()),
        ("examples/data.bin", "binary"),
        ("src/lib.rs", "pub fn run() {}\n"),
    ]);
    let (version, run) = index_and_get_run(&app, &repo).await?;

    assert!(version.fallback);
    assert_eq!(run.stats.expect("stats")["fallback"], json!(true));
    assert_eq!(
        documents(version.id).await?,
        pairs(&[("README.md", "md"), ("examples/basic.rs", "example")])
    );
    let example = Snippet::query()
        .filter(Snippet::library_version_id.eq(version.id) & Snippet::language.eq("rust"))
        .first_or_fail()
        .await?;
    assert_eq!(example.title, "Example: examples/basic.rs");
    assert!(
        example
            .source_url
            .ends_with(&format!("/blob/{}/examples/basic.rs", repo.head())),
        "{}",
        example.source_url
    );
    Ok(())
}

#[laravel::test]
async fn repo_with_docs_does_not_fall_back(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let (version, run) = index_and_get_run(&app, &repo).await?;
    assert!(!version.fallback);
    assert_eq!(run.stats.expect("stats")["fallback"], json!(false));
    app.assert_database_missing("documents", json!({ "kind": "example" }))
        .await;
    Ok(())
}

#[laravel::test]
async fn readme_rst_counts_as_a_readme(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        (
            "README.rst",
            "Demo\n====\n\nDemo is a small library whose README is reStructuredText.\n",
        ),
        ("examples/a.py", "import demo\n\ndemo.run()\n"),
    ]);
    let (version, _) = index_and_get_run(&app, &repo).await?;
    assert!(version.fallback);
    assert_eq!(
        documents(version.id).await?,
        pairs(&[("README.rst", "rst"), ("examples/a.py", "example")])
    );
    Ok(())
}

#[laravel::test]
async fn readme_without_an_extension_is_markdown(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[
        (
            "README",
            "# Demo\n\nDemo is a small library whose README has no extension.\n",
        ),
        ("example/main.go", "package main\n\nfunc main() {}\n"),
    ]);
    let (version, _) = index_and_get_run(&app, &repo).await?;
    assert!(version.fallback);
    assert_eq!(
        documents(version.id).await?,
        pairs(&[("README", "md"), ("example/main.go", "example")])
    );
    Ok(())
}

#[laravel::test]
async fn fallback_examples_are_capped_and_filtered(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let names: Vec<String> = (0..105).map(|index| format!("examples/e{index:03}.rs")).collect();
    let mut files: Vec<(&str, &str)> = names
        .iter()
        .map(|name| (name.as_str(), "fn main() { demo::run(); }\n"))
        .collect();
    files.extend([
        (
            "README.md",
            "# Demo\n\nDemo is a small library with very many examples.\n",
        ),
        ("examples/skip/x.rs", "fn skipped() {}\n"),
        ("examples/node_modules/y.js", "skipped();\n"),
        ("context9.json", r#"{"excludeFolders": ["examples/skip"]}"#),
    ]);
    let repo = Repo::new(&files);
    let (version, _) = index_and_get_run(&app, &repo).await?;
    let documents = documents(version.id).await?;
    assert_eq!(documents.len(), 101, "{documents:?}");
    assert!(
        documents
            .iter()
            .all(|(path, _)| !path.contains("skip") && !path.contains("node_modules"))
    );
    Ok(())
}

#[laravel::test]
async fn a_license_no_longer_in_the_repo_is_cleared(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[(
        "docs/a.md",
        "# A\n\nThe demo library routes requests to handlers in your app.\n",
    )]);
    let library = create!(Library {
        slug: "/acme/demo",
        title: "demo",
        description: "",
        repo_url: repo.url(),
        license: "MIT",
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;
    index_from(&app, &version, &repo).await?;
    assert_eq!(
        LibraryVersion::find_or_fail(version.id).await?.state,
        VersionState::Finalized
    );
    assert_eq!(Library::find_or_fail(library.id).await?.license, None);
    Ok(())
}

#[laravel::test]
async fn one_bad_field_does_not_fail_the_library(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let long = "x".repeat(300);
    let config = json!({ "description": "Owner text with a NUL \u{0} in it", "redirect": format!("/acme/{long}") });
    let repo = Repo::new(&[
        ("context9.json", &config.to_string()),
        (
            "docs/a.md",
            &format!("# A\n\nA fence info word longer than the column holds.\n\n```{long}\nlet a = 1;\n```\n"),
        ),
    ]);
    // A default branch whose name is longer than the column holds.
    let branch = format!("{}/{}", "b".repeat(200), "c".repeat(100));
    let status = support::isolated::command("git")
        .args(["branch", "-m", "main", &branch])
        .current_dir(&repo.path)
        .status()?;
    assert!(status.success());

    let (version, run) = index_and_get_run(&app, &repo).await?;

    assert_eq!(version.state, VersionState::Finalized, "{:?}", version.error);
    let library = Library::find_or_fail(version.library_id).await?;
    assert_eq!(library.description, "Owner text with a NUL \u{fffd} in it");
    assert_eq!(library.default_branch, None);
    let warnings = warnings(&run);
    assert!(warnings.iter().any(|w| w.contains("`redirect`")), "{warnings:?}");
    let code = Snippet::first_where(Snippet::content.eq("let a = 1;"))
        .await?
        .expect("code");
    assert_eq!(code.language, None);
    Ok(())
}
