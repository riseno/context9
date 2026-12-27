//! Which of a repository's files are indexed: translations, test fixtures and generated files
//! stay out.

mod support;

use app::models::{Document, IndexRun, Library, LibraryVersion};
use app::workflows::IndexLibraryVersion;
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::{Value, json};
use support::git::Repo;
use support::{MIT, fake_embeddings};

const ENGLISH: &str = "# Guide\n\nThe guide says routes are declared with attributes.";
const JAPANESE: &str = "# ガイド\n\nこのガイドではルートを属性で宣言する方法を説明します。\
    属性はハンドラーの上に書き、パスと HTTP メソッドを指定します。起動時にすべてのルートが登録され、重複したパスはエラーになります。";

/// Indexes a repository of `files`; returns the staged documents' paths and the run's warnings.
async fn index(app: &Application, files: &[(&str, &str)]) -> laravel::Result<(Vec<String>, Vec<String>)> {
    index_with(app, None, files).await
}

/// [`index`] for a library whose last good config is `stored`.
async fn index_with(
    app: &Application,
    stored: Option<Value>,
    files: &[(&str, &str)],
) -> laravel::Result<(Vec<String>, Vec<String>)> {
    let _http = fake_embeddings();
    let repo = Repo::new(&[files, &[("LICENSE", MIT)]].concat());
    let library = create!(Library {
        slug: "/acme/i18n-lib",
        title: "i18n-lib",
        description: "",
        repo_url: repo.url(),
        config: stored
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let documents = Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .get()
        .await?;
    let mut paths: Vec<String> = documents.into_iter().map(|document| document.path).collect();
    paths.sort();
    let run = IndexRun::first_where(IndexRun::library_version_id.eq(version.id)).await?;
    let warnings = serde_json::from_value(run.expect("run").stats.expect("stats")["warnings"].clone())?;
    Ok((paths, warnings))
}

#[laravel::test]
async fn translated_pages_are_left_out_and_counted(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("docs/index.md", ENGLISH),
            ("docs/ja/index.md", JAPANESE),
            ("docs/de/index.md", ENGLISH),
        ],
    )
    .await?;

    assert_eq!(paths, ["docs/index.md"]);
    assert_eq!(warnings, ["left out 2 translated files"]);
    Ok(())
}

#[laravel::test]
async fn test_fixtures_and_generated_files_are_left_out_and_counted(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("docs/guide.md", ENGLISH),
            ("test/fixtures/x.md", ENGLISH),
            ("vendor/x/README.md", ENGLISH),
        ],
    )
    .await?;

    assert_eq!(paths, ["docs/guide.md"]);
    assert_eq!(warnings, ["left out 2 test or generated files"]);
    Ok(())
}

#[laravel::test]
async fn fixtures_under_a_listed_folder_are_kept(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("context9.json", r#"{"folders": ["docs", "tests"]}"#),
            ("docs/guide.md", ENGLISH),
            ("tests/usage.md", ENGLISH),
            ("test/fixtures/x.md", ENGLISH),
        ],
    )
    .await?;

    assert_eq!(paths, ["docs/guide.md", "tests/usage.md"]);
    assert_eq!(warnings, ["left out 1 test or generated files"]);
    Ok(())
}

#[laravel::test]
async fn a_broken_config_keeps_the_folders_last_listed(app: Application) -> laravel::Result<()> {
    let (paths, _) = index_with(
        &app,
        Some(json!({ "folders": ["tests"] })),
        &[("context9.json", "{"), ("tests/usage.md", ENGLISH)],
    )
    .await?;

    assert_eq!(paths, ["tests/usage.md"]);
    Ok(())
}

#[laravel::test]
async fn a_translations_folder_is_left_out_beside_english_docs(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(&app, &[("docs/guide.md", ENGLISH), ("docs/locales/de.md", ENGLISH)]).await?;

    assert_eq!(paths, ["docs/guide.md"]);
    assert_eq!(warnings, ["left out 1 translated files"]);
    Ok(())
}

#[laravel::test]
async fn translations_stay_when_the_repository_has_no_english_docs(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(&app, &[("docs/locales/de.md", ENGLISH)]).await?;

    assert_eq!(paths, ["docs/locales/de.md"]);
    assert_eq!(
        warnings,
        ["kept the translated docs: the repository has no English ones"]
    );
    Ok(())
}

#[laravel::test]
async fn a_page_in_another_script_is_left_out_by_its_text(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(&app, &[("README.md", ENGLISH), ("docs/guide.md", JAPANESE)]).await?;

    assert_eq!(paths, ["README.md"]);
    assert_eq!(warnings, ["left out 1 translated files (by their script)"]);
    Ok(())
}

#[laravel::test]
async fn a_library_written_in_another_script_is_kept(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(&app, &[("README.md", JAPANESE), ("docs/guide.md", JAPANESE)]).await?;

    assert_eq!(paths, ["README.md", "docs/guide.md"]);
    assert!(warnings.is_empty(), "{warnings:?}");
    Ok(())
}

/// The README and examples a repository without docs falls back to: code says nothing about the
/// library's language, and an example under a test folder is a fixture.
#[laravel::test]
async fn the_fallback_keeps_a_readme_in_another_script_and_no_test_examples(app: Application) -> laravel::Result<()> {
    let (paths, _) = index(
        &app,
        &[
            ("README.md", JAPANESE),
            ("examples/a.rs", "fn main() {\n    println!(\"hello\");\n}\n"),
            ("examples/test/b.rs", "fn main() {}\n"),
        ],
    )
    .await?;

    assert_eq!(paths, ["README.md", "examples/a.rs"]);
    Ok(())
}

fn with_translations() -> Application {
    app::testing::configure()
        .with_env("INGEST_INDEX_TRANSLATIONS", "true")
        .create()
}

#[laravel::test(app = with_translations)]
async fn the_switch_keeps_every_translation(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("docs/guide.md", ENGLISH),
            ("docs/ja/guide.md", JAPANESE),
            ("docs/other.md", JAPANESE),
        ],
    )
    .await?;

    assert_eq!(paths, ["docs/guide.md", "docs/ja/guide.md", "docs/other.md"]);
    assert!(warnings.is_empty(), "{warnings:?}");
    Ok(())
}
