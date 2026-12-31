//! Which of a repository's files are indexed: translations, test fixtures and generated files
//! stay out, and release history is capped to its newest sections.

mod support;

use app::config::ingest::Ingest;
use app::ingest::register;
use app::ingest::select::select_files;
use app::ingest::source;
use app::ingest::source::DocFile;
use app::models::{Document, IndexRun, Library, LibraryKind, LibraryVersion, Snippet};
use app::workflows::IndexLibraryVersion;
use context9_parser::Format;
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
    index_repo(app, stored, &repo_of(files)).await
}

fn repo_of(files: &[(&str, &str)]) -> Repo {
    Repo::new(&[files, &[("LICENSE", MIT)]].concat())
}

/// [`index_with`] for a repository that outlives the run.
async fn index_repo(
    app: &Application,
    stored: Option<Value>,
    repo: &Repo,
) -> laravel::Result<(Vec<String>, Vec<String>)> {
    let _http = fake_embeddings();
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
async fn translations_under_a_listed_translation_folder_are_kept(app: Application) -> laravel::Result<()> {
    let (paths, _) = index(
        &app,
        &[
            ("context9.json", r#"{"folders": ["docs", "i18n/ja", "i18n/fr/docs"]}"#),
            ("docs/guide.md", ENGLISH),
            ("docs/setup.md", ENGLISH),
            ("docs/usage.md", ENGLISH),
            ("docs/intro.md", JAPANESE),
            ("docs/de/guide.md", ENGLISH),
            ("i18n/ja/guide.md", JAPANESE),
            ("i18n/fr/docs/guide.md", ENGLISH),
        ],
    )
    .await?;

    assert_eq!(
        paths,
        [
            "docs/guide.md",
            "docs/setup.md",
            "docs/usage.md",
            "i18n/fr/docs/guide.md",
            "i18n/ja/guide.md"
        ]
    );
    Ok(())
}

#[laravel::test]
async fn test_fixtures_and_generated_files_are_left_out_and_counted(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("docs/guide.md", ENGLISH),
            ("test/fixtures/x.md", ENGLISH),
            ("_build/x.md", ENGLISH),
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
    assert!(warnings.is_empty(), "{warnings:?}");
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

/// A file the config or the default excludes reject is not an English page of the docs.
#[laravel::test]
async fn translations_stay_when_the_only_english_files_are_excluded(app: Application) -> laravel::Result<()> {
    let (paths, _) = index(
        &app,
        &[
            (".github/PULL_REQUEST_TEMPLATE.md", ENGLISH),
            ("docs/ja/guide.md", JAPANESE),
        ],
    )
    .await?;

    assert_eq!(paths, ["docs/ja/guide.md"]);
    Ok(())
}

/// Most of the pages are in another script, so that is the library's language.
#[laravel::test]
async fn a_mostly_japanese_library_keeps_its_english_and_code_heavy_pages(app: Application) -> laravel::Result<()> {
    let code =
        "# 使い方\n\n```sh\ncargo install demo --locked --features full\ndemo serve --port 8080 --verbose\n```\n";
    let (paths, warnings) = index(
        &app,
        &[
            ("CONTRIBUTING.md", ENGLISH),
            ("docs/a.md", JAPANESE),
            ("docs/b.md", JAPANESE),
            ("docs/c.md", JAPANESE),
            ("docs/install.md", code),
        ],
    )
    .await?;

    assert_eq!(
        paths,
        [
            "CONTRIBUTING.md",
            "docs/a.md",
            "docs/b.md",
            "docs/c.md",
            "docs/install.md"
        ]
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    Ok(())
}

#[laravel::test]
async fn a_readme_in_another_script_keeps_every_page(app: Application) -> laravel::Result<()> {
    let (paths, warnings) = index(
        &app,
        &[
            ("README.md", JAPANESE),
            ("docs/a.md", ENGLISH),
            ("docs/b.md", ENGLISH),
            ("docs/c.md", JAPANESE),
            ("docs/ja/d.md", JAPANESE),
        ],
    )
    .await?;

    assert_eq!(
        paths,
        ["README.md", "docs/a.md", "docs/b.md", "docs/c.md", "docs/ja/d.md"]
    );
    assert_eq!(
        warnings,
        ["kept the translated docs: the repository has no English ones"]
    );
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

/// A changelog with one section per version, in the order given.
fn changelog(versions: impl IntoIterator<Item = usize>) -> String {
    versions
        .into_iter()
        .map(|v| format!("## 1.{v}.0\n\nRelease 1.{v}.0 changes how the router matches its paths.\n\n"))
        .collect()
}

fn releases(versions: impl IntoIterator<Item = usize>) -> Vec<String> {
    versions.into_iter().map(|v| format!("1.{v}.0")).collect()
}

/// Indexes `files`, twice with `force`; returns each run's `(path, title)` of every snippet, in
/// document and file order, and the last run's stats.
async fn index_history(app: &Application, files: &[(&str, &str)]) -> laravel::Result<(Vec<(String, String)>, Value)> {
    let repo = repo_of(files);
    index_repo(app, None, &repo).await?;
    let library = Library::first_where(Library::slug.eq("/acme/i18n-lib"))
        .await?
        .expect("library");
    let version = LibraryVersion::first_where(LibraryVersion::library_id.eq(library.id))
        .await?
        .expect("version");
    let first = snippets(version.id).await?;
    let _http = fake_embeddings();
    app.workflow(IndexLibraryVersion::forced(version.id))
        .await
        .assert_completed();
    assert_eq!(snippets(version.id).await?, first);
    let runs = IndexRun::query()
        .filter(IndexRun::library_version_id.eq(version.id))
        .order_by(IndexRun::id)
        .get()
        .await?;
    let stats = runs.into_iter().last().and_then(|run| run.stats).expect("stats");
    Ok((first, stats))
}

async fn snippets(version_id: u64) -> laravel::Result<Vec<(String, String)>> {
    let documents = Document::query()
        .filter(Document::library_version_id.eq(version_id))
        .order_by(Document::path)
        .get()
        .await?;
    let mut found = Vec::new();
    for document in documents {
        let rows = Snippet::query()
            .filter(Snippet::document_id.eq(document.id))
            .order_by(Snippet::position)
            .get()
            .await?;
        found.extend(rows.into_iter().map(|row| (document.path.clone(), row.title)));
    }
    Ok(found)
}

fn titles_of<'a>(found: &'a [(String, String)], path: &str) -> Vec<&'a str> {
    let in_path = found.iter().filter(|(at, _)| at == path);
    in_path.map(|(_, title)| title.as_str()).collect()
}

#[laravel::test]
async fn a_changelog_keeps_its_newest_sections_and_its_library_indexes(app: Application) -> laravel::Result<()> {
    let log = changelog((1..=100).rev());
    let (found, stats) = index_history(&app, &[("CHANGELOG.md", &log)]).await?;

    assert_eq!(titles_of(&found, "CHANGELOG.md"), releases((61..=100).rev()));
    assert_eq!(stats["history_kept"], 40);
    assert_eq!(stats["history_dropped"], 60);
    assert_eq!(stats["warnings"], json!(["release history: kept 40 of 100 snippets"]));
    Ok(())
}

#[laravel::test]
async fn a_changelog_written_oldest_first_keeps_its_end(app: Application) -> laravel::Result<()> {
    let log = changelog(1..=100);
    let (found, _) = index_history(&app, &[("CHANGELOG.md", &log)]).await?;

    assert_eq!(titles_of(&found, "CHANGELOG.md"), releases(61..=100));
    Ok(())
}

#[laravel::test]
async fn history_files_share_one_budget_newest_version_first(app: Application) -> laravel::Result<()> {
    let older = changelog((1..=30).rev());
    let newer = changelog((31..=60).rev());
    let (found, _) = index_history(
        &app,
        &[("docs/releases/1.0.1.md", &older), ("docs/releases/5.2.1.md", &newer)],
    )
    .await?;

    assert_eq!(titles_of(&found, "docs/releases/5.2.1.md"), releases((31..=60).rev()));
    assert_eq!(titles_of(&found, "docs/releases/1.0.1.md"), releases((21..=30).rev()));
    Ok(())
}

#[laravel::test]
async fn the_newest_feature_release_notes_are_kept_whole_outside_the_budget(app: Application) -> laravel::Result<()> {
    let notes = changelog((1..=45).rev());
    let (found, stats) = index_history(
        &app,
        &[
            ("docs/releases/4.2.md", &notes),
            ("docs/releases/5.0.md", &notes),
            ("docs/releases/5.1.md", &notes),
            ("docs/releases/5.2.md", &notes),
        ],
    )
    .await?;

    assert_eq!(titles_of(&found, "docs/releases/5.0.md").len(), 45);
    assert_eq!(titles_of(&found, "docs/releases/5.2.md").len(), 45);
    assert_eq!(titles_of(&found, "docs/releases/4.2.md").len(), 40);
    assert_eq!(stats["history_kept"], 175);
    assert_eq!(stats["history_dropped"], 5);
    Ok(())
}

#[laravel::test]
async fn history_files_without_versions_in_their_names_go_by_path(app: Application) -> laravel::Result<()> {
    let first = changelog((1..=40).rev());
    let second = changelog((41..=80).rev());
    let (found, stats) = index_history(
        &app,
        &[
            ("packages/b/CHANGELOG.md", &second),
            ("packages/a/CHANGELOG.md", &first),
        ],
    )
    .await?;

    assert_eq!(titles_of(&found, "packages/a/CHANGELOG.md"), releases((1..=40).rev()));
    assert_eq!(found.len(), 40);
    assert_eq!(stats["documents"], 1);
    Ok(())
}

#[laravel::test]
async fn guides_are_not_capped(app: Application) -> laravel::Result<()> {
    let upgrading = changelog((1..=50).rev());
    // Named as a changelog, but its headings name no release: a migration guide.
    let migration: String = (1..=50)
        .map(|n| format!("## Option {n}\n\nThe option is now declared with an attribute on the handler.\n\n"))
        .collect();
    let (found, _) = index_history(
        &app,
        &[("docs/upgrading.md", &upgrading), ("docs/changelog.md", &migration)],
    )
    .await?;

    assert_eq!(titles_of(&found, "docs/upgrading.md").len(), 50);
    assert_eq!(titles_of(&found, "docs/changelog.md").len(), 50);
    Ok(())
}

fn without_history() -> Application {
    app::testing::configure()
        .with_env("INGEST_HISTORY_SNIPPETS", "0")
        .create()
}

#[laravel::test(app = without_history)]
async fn a_budget_of_zero_indexes_no_history(app: Application) -> laravel::Result<()> {
    let log = changelog((1..=5).rev());
    let (paths, warnings) = index(&app, &[("README.md", ENGLISH), ("CHANGELOG.md", &log)]).await?;

    assert_eq!(paths, ["README.md"]);
    assert_eq!(warnings, ["release history: kept 0 of 5 snippets"]);
    Ok(())
}

#[laravel::test]
async fn upgrade_and_migration_guides_stay_whole_in_a_release_folder(app: Application) -> laravel::Result<()> {
    let guide = changelog((1..=50).rev());
    let (found, _) = index_history(
        &app,
        &[
            ("docs/releases/migrating.md", &guide),
            ("docs/whats-new/upgrading-to-2.md", &guide),
        ],
    )
    .await?;

    assert_eq!(titles_of(&found, "docs/releases/migrating.md").len(), 50);
    assert_eq!(titles_of(&found, "docs/whats-new/upgrading-to-2.md").len(), 50);
    Ok(())
}

#[laravel::test]
async fn a_heading_that_is_not_a_release_does_not_turn_a_file_around(app: Application) -> laravel::Result<()> {
    let log = format!(
        "## Dropping Python 1.0\n\nSupport for the old interpreter is removed from the router.\n\n{}",
        changelog((1..=50).rev())
    );
    let (found, _) = index_history(&app, &[("CHANGELOG.md", &log)]).await?;

    assert_eq!(titles_of(&found, "CHANGELOG.md")[1..], releases((12..=50).rev()));
    Ok(())
}

#[laravel::test]
async fn changelog_fragments_take_the_budget_after_versioned_releases(app: Application) -> laravel::Result<()> {
    let notes = changelog((1..=40).rev());
    let fragment = "# Fixed\n\nThe router no longer matches a path twice when it ends in a slash.\n";
    let (found, _) = index_history(
        &app,
        &[("changelog.d/900.fix.md", fragment), ("docs/releases/1.0.1.md", &notes)],
    )
    .await?;

    assert_eq!(titles_of(&found, "docs/releases/1.0.1.md").len(), 40);
    assert_eq!(found.len(), 40);
    Ok(())
}

fn thirty_files() -> Application {
    app::testing::configure().with_env("INGEST_MAX_FILES", "30").create()
}

#[laravel::test(app = thirty_files)]
async fn past_the_files_cap_the_docs_folder_is_kept(app: Application) -> laravel::Result<()> {
    let page = |name: &str| {
        (
            format!("{name}.md"),
            format!("# {name}\n\nThe page {name} explains one part of the router.\n"),
        )
    };
    let pages: Vec<(String, String)> = (0..40)
        .map(|i| page(&format!("docs/{i:02}")))
        .chain((0..50).map(|i| page(&format!("test/fixtures/{i:02}"))))
        .chain((0..5).map(|i| page(&format!("extra/{i}"))))
        .collect();
    let files: Vec<(&str, &str)> = pages
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();

    let (paths, warnings) = index(&app, &files).await?;

    assert_eq!(paths, (0..30).map(|i| format!("docs/{i:02}.md")).collect::<Vec<_>>());
    assert_eq!(
        warnings,
        [
            "left out 50 test or generated files",
            "kept 30 of 45 documentation files; left out the rest by depth, most under docs (10), extra (5)",
        ]
    );
    Ok(())
}

fn doc_file(path: impl Into<String>, bytes: u64) -> DocFile {
    DocFile {
        path: path.into(),
        abs: Default::default(),
        bytes,
        format: context9_parser::Format::Md,
        url: None,
    }
}

fn selected(files: Vec<DocFile>, max_files: usize, max_total_bytes: u64) -> (Vec<String>, Vec<String>) {
    let mut config = Ingest::current();
    (config.max_files, config.max_total_bytes) = (max_files, max_total_bytes);
    let (files, warnings) = select_files(files, &config);
    (files.into_iter().map(|file| file.path).collect(), warnings)
}

#[laravel::test]
async fn package_readmes_are_kept_by_depth(_app: Application) {
    let files = (0..3000)
        .map(|i| doc_file(format!("packages/{i:04}/README.md"), 1))
        .chain([doc_file("README.md", 1)])
        .collect();

    let (paths, warnings) = selected(files, 2000, u64::MAX);

    assert_eq!(paths.len(), 2000);
    assert_eq!(paths[0], "README.md");
    assert_eq!(paths[1999], "packages/1998/README.md");
    assert_eq!(
        warnings,
        ["kept 2000 of 3001 documentation files; left out the rest by depth, most under packages (1001)"]
    );
}

#[laravel::test]
async fn the_best_files_are_taken_until_the_next_passes_the_byte_cap(_app: Application) {
    let files = [
        "CHANGELOG.md",
        "a.md",
        "pkg/README.md",
        "guides/deep/page.md",
        "website/docs/intro.md",
        "README.md",
        "docs/releases/1.0.md",
        "docs/releases/2.0.md",
    ];
    let best = |count: u64| {
        let files = files.iter().map(|path| doc_file(*path, 10)).collect();
        // Five bytes past `count` files: the next would pass the cap.
        selected(files, 100, count * 10 + 5).0
    };

    assert_eq!(best(1), ["README.md"]);
    assert_eq!(best(3), ["README.md", "guides/deep/page.md", "website/docs/intro.md"]);
    let without_history = [
        "README.md",
        "a.md",
        "guides/deep/page.md",
        "pkg/README.md",
        "website/docs/intro.md",
    ];
    assert_eq!(best(5), without_history);
    // Release history comes after every other file, the current log and then the newest first.
    assert!(best(6).contains(&"CHANGELOG.md".to_owned()));
    assert!(best(7).contains(&"docs/releases/2.0.md".to_owned()));
    assert_eq!(best(8).len(), 8);
}

#[laravel::test]
async fn asciidoc_and_rdoc_files_are_read(app: Application) -> laravel::Result<()> {
    let adoc =
        "= Guide\n\nThe guide says routes are declared with attributes.\n\n[source,java]\n----\nclass A {}\n----\n";
    let (paths, warnings) = index(
        &app,
        &[
            ("README.adoc", adoc),
            ("docs/a.adoc", adoc),
            ("docs/b.asciidoc", adoc),
            (
                "docs/c.rdoc",
                "= C\n\nThe guide says routes are declared with attributes.\n",
            ),
            ("docs/ja/a.adoc", adoc),
        ],
    )
    .await?;

    assert_eq!(paths, ["README.adoc", "docs/a.adoc", "docs/b.asciidoc", "docs/c.rdoc"]);
    assert_eq!(warnings, ["left out 1 translated files"]);
    let java = Snippet::query().filter(Snippet::language.eq("java")).count().await?;
    assert_eq!(java, 3);
    Ok(())
}

#[laravel::test]
async fn files_in_unread_formats_are_counted_and_warned_about_past_five(app: Application) -> laravel::Result<()> {
    let mut files = vec![("docs/guide.md", ENGLISH), ("test/fixtures/x.org", ENGLISH)];
    let unread = ["a.org", "b.org", "c.pod", "d.wiki", "e.textile", "f.textile"];
    files.extend(unread.map(|path| (path, ENGLISH)));

    let (paths, warnings) = index(&app, &files).await?;

    assert_eq!(paths, ["docs/guide.md"]);
    assert_eq!(
        warnings,
        ["skipped 6 files in unread formats: .org (2), .pod (1), .textile (2), .wiki (1)"]
    );
    let run = IndexRun::query().first_or_fail().await?;
    assert_eq!(
        run.stats.expect("stats")["skipped_formats"],
        json!({ "org": 2, "pod": 1, "textile": 2, "wiki": 1 })
    );
    Ok(())
}

/// A root `conf.py` naming `.txt` made every `.txt` of the repository reST. It now counts
/// for `docs/`, `doc/` and a directory holding a root document (`manual/`).
#[laravel::test]
async fn a_root_conf_py_does_not_make_test_txt_files_rst(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[
        ("conf.py", "project = 'demo'\nsource_suffix = ['.rst', '.txt']\n"),
        ("docs/index.txt", "Demo\n====\n\n.. toctree::\n\n   topics/db\n"),
        (
            "docs/topics/db.txt",
            "Databases\n=========\n\nConnect with ``DATABASES``.\n",
        ),
        ("manual/contents.txt", "The manual, its first page.\n"),
        ("tests/data/notes.txt", "plain notes a test reads\n"),
    ]);
    let name = format!("acme/demo-{}", laravel::str::ulid().to_string().to_lowercase());
    let registered = register::register(LibraryKind::Git, &name, None, Some(&repo.url()))
        .await
        .expect("registered");

    let fetch = source::fetch(&registered.library, &registered.version).await?;

    let parsed: Vec<(&str, Format)> = fetch
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.format))
        .collect();
    assert_eq!(
        parsed,
        [
            ("docs/index.txt", Format::Rst),
            ("docs/topics/db.txt", Format::Rst),
            ("manual/contents.txt", Format::Rst)
        ]
    );
    Ok(())
}
