//! `library:prune-history` and `library:prune-translations` take out of an indexed library what a
//! fresh index would leave out, and nothing else.

mod support;

use app::models::{Document, Library, LibraryState, LibraryVersion, Snippet, SnippetKind, Takedown};
use laravel::db;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use support::{fake_embeddings, seed_demo};

const JAPANESE: &str = "このガイドではルートを属性で宣言する方法を説明します。属性はハンドラーの上に書きます。";

async fn demo() -> laravel::Result<(Library, LibraryVersion)> {
    seed_demo().await?;
    let library = Library::query()
        .filter(Library::slug.eq("/acme/demo"))
        .first_or_fail()
        .await?;
    let version = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id))
        .first_or_fail()
        .await?;
    Ok((library, version))
}

/// Adds a served document holding one snippet per title and content.
async fn add(version: &LibraryVersion, path: &str, snippets: &[(&str, &str)]) -> laravel::Result<()> {
    let document = create!(Document::factory() {
        library_version: version,
        generation: version.generation,
        path,
    })
    .await?;
    for (position, (title, content)) in snippets.iter().enumerate() {
        create!(Snippet::factory() {
            library_version: version,
            document: &document,
            generation: version.generation,
            kind: SnippetKind::Info,
            title: *title,
            content: *content,
            position: i32::try_from(position).expect("a small position"),
        })
        .await?;
    }
    Ok(())
}

/// A changelog of `count` releases, newest first.
async fn add_changelog(version: &LibraryVersion, path: &str, count: usize) -> laravel::Result<()> {
    let titles: Vec<String> = (0..count).map(|at| format!("{}.0.0", count - at)).collect();
    let snippets: Vec<(&str, &str)> = titles.iter().map(|title| (title.as_str(), "Fixed routing.")).collect();
    add(version, path, &snippets).await
}

/// Every served document as `path: snippets`, the version's recorded total last.
async fn held(version: &LibraryVersion) -> laravel::Result<Vec<String>> {
    let documents = Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .order_by(Document::path)
        .get()
        .await?;
    let mut held = Vec::new();
    for document in documents {
        let snippets = Snippet::query()
            .filter(Snippet::document_id.eq(document.id))
            .count()
            .await?;
        held.push(format!("{}: {snippets}", document.path));
    }
    let version = LibraryVersion::find_or_fail(version.id).await?;
    held.push(format!("total: {}", version.total_snippets));
    Ok(held)
}

async fn run(app: &Application, command: &str, expected: &str) {
    app.command(command)
        .await
        .assert_successful()
        .assert_output_contains(expected);
}

/// Runs a command that leaves something alone and says why.
async fn run_noting(app: &Application, command: &str, note: &str) {
    app.command(command)
        .await
        .assert_successful()
        .assert_error_output_contains(note);
}

#[laravel::test]
async fn a_dry_run_changes_nothing(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 100).await?;
    let before = held(&version).await?;

    run(&app, "library:prune-history", "would remove 60 snippets").await;

    assert_eq!(held(&version).await?, before);
    Ok(())
}

#[laravel::test]
async fn apply_keeps_the_newest_history_and_the_guides_and_runs_once(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 45).await?;
    add_changelog(&version, "CHANGELOG-1.md", 5).await?;
    add(&version, "docs/upgrading.md", &[("2.0.0", "Rename the handler.")]).await?;

    run(&app, "library:prune-history /acme/demo --apply", "freed 10 snippets").await;

    let expected = [
        "CHANGELOG.md: 40",
        "docs/routing.md: 2",
        "docs/upgrading.md: 1",
        "total: 43",
    ];
    assert_eq!(held(&version).await?, expected);
    let newest = Snippet::query().filter(Snippet::title.eq("45.0.0")).count().await?;
    assert_eq!(newest, 1);
    run(&app, "library:prune-history --apply", "freed 0 snippets").await;
    assert_eq!(held(&version).await?, expected);
    Ok(())
}

#[laravel::test]
async fn keep_sets_the_budget_and_a_version_is_never_emptied(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    Document::query()
        .filter(Document::library_version_id.eq(version.id))
        .delete()
        .await?;
    add_changelog(&version, "CHANGELOG.md", 50).await?;

    run_noting(
        &app,
        "library:prune-history --apply --keep 0",
        "it would be left with no snippets",
    )
    .await;
    run(&app, "library:prune-history --apply", "freed 10 snippets").await;
    assert_eq!(held(&version).await?, ["CHANGELOG.md: 40", "total: 40"]);
    run(&app, "library:prune-history --apply --keep 3", "freed 37 snippets").await;
    Ok(())
}

#[laravel::test]
async fn a_staged_version_is_left_for_later(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 50).await?;
    create!(Document::factory() {
        library_version: &version,
        generation: 2,
        path: "docs/next.md",
    })
    .await?;

    run_noting(&app, "library:prune-history --apply", "a newer generation is staged").await;
    run(&app, "library:prune-history --apply", "skipped 1 versions").await;

    assert_eq!(Snippet::query().count().await?, 52);
    Ok(())
}

#[laravel::test]
async fn disallowed_and_taken_down_libraries_are_skipped(app: Application) -> laravel::Result<()> {
    let (mut library, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 50).await?;
    update!(library {
        state: LibraryState::Disallowed
    })
    .await?;
    run_noting(&app, "library:prune-history --apply", "/acme/demo: skipped").await;

    update!(library {
        state: LibraryState::Active
    })
    .await?;
    create!(Takedown {
        slug: "/acme/demo",
        repo_url: "https://github.com/acme/demo",
        reason: "asked",
        requested_by: "owner",
    })
    .await?;
    run_noting(&app, "library:prune-history --apply", "/acme/demo: skipped").await;

    assert_eq!(Snippet::query().count().await?, 52);
    Ok(())
}

#[laravel::test]
async fn a_run_that_fails_between_batches_is_finished_by_the_next(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 42).await?;
    add_changelog(&version, "CHANGELOG-1.md", 3).await?;
    db::query!(
        "CREATE FUNCTION refuse() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF (SELECT path FROM documents WHERE id = OLD.document_id) = 'CHANGELOG.md' THEN
                 RAISE EXCEPTION 'simulated failure';
             END IF;
             RETURN OLD;
         END $$"
    )
    .statement()
    .await?;
    db::query!("CREATE TRIGGER refuse BEFORE DELETE ON snippets FOR EACH ROW EXECUTE FUNCTION refuse()")
        .statement()
        .await?;

    app.command("library:prune-history --apply --batch 1")
        .await
        .assert_failed();
    let halfway = ["CHANGELOG.md: 42", "docs/routing.md: 2", "total: 44"];
    assert_eq!(held(&version).await?, halfway);

    db::query!("DROP TRIGGER refuse ON snippets").statement().await?;
    db::query!("DROP FUNCTION refuse()").statement().await?;
    run(&app, "library:prune-history --apply --batch 1", "freed 2 snippets").await;
    assert_eq!(
        held(&version).await?,
        ["CHANGELOG.md: 40", "docs/routing.md: 2", "total: 42"]
    );
    Ok(())
}

#[laravel::test]
async fn a_cached_answer_does_not_outlive_a_prune(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let (_, version) = demo().await?;
    add(
        &version,
        "CHANGELOG.md",
        &[
            ("2.0.0", "Zebra routing arrived."),
            ("1.0.0", "Walrus routing arrived."),
        ],
    )
    .await?;
    let ask = "/api/v2/context?libraryId=/acme/demo&query=walrus+routing";
    app.get(ask).await.assert_ok().assert_see("Walrus routing");

    run(&app, "library:prune-history --apply --keep 1", "freed 1 snippets").await;

    app.get(ask).await.assert_ok().assert_dont_see("Walrus routing");
    Ok(())
}

#[laravel::test]
async fn it_says_what_was_freed_and_that_the_file_does_not_shrink(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add_changelog(&version, "CHANGELOG.md", 41).await?;

    run(
        &app,
        "library:prune-history --apply",
        "MB of rows; the file shrinks only after VACUUM FULL)",
    )
    .await;
    Ok(())
}

#[laravel::test]
async fn translated_pages_are_removed_beside_their_english(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "README.md", &[("Demo", "Routing for your app.")]).await?;
    add(&version, "docs/de/routing.md", &[("Routing", "Pfade.")]).await?;
    add(&version, "docs/notes.md", &[("ガイド", JAPANESE)]).await?;

    run(&app, "library:prune-translations", "would remove 1 snippets").await;
    run(&app, "library:prune-translations --apply", "freed 1 snippets").await;

    // Only a re-index, which reads the raw file, judges a page by its script.
    let expected = ["docs/notes.md: 1", "docs/routing.md: 2", "README.md: 1", "total: 4"];
    assert_eq!(held(&version).await?, expected);
    run(&app, "library:prune-translations --apply", "freed 0 snippets").await;
    Ok(())
}

#[laravel::test]
async fn translations_stay_where_a_fresh_index_would_keep_them(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "docs/de/routing.md", &[("Routing", "Pfade.")]).await?;
    // No README to tell the library's language by.
    run_noting(&app, "library:prune-translations --apply", "no root README").await;

    add(&version, "README.md", &[("ガイド", JAPANESE)]).await?;
    add(&version, "docs/notes.md", &[("ガイド", JAPANESE)]).await?;
    add(&version, "CHANGELOG.ja.md", &[("1.0.0", JAPANESE)]).await?;
    run(&app, "library:prune-translations --apply", "freed 0 snippets").await;
    assert_eq!(Snippet::query().count().await?, 6);
    Ok(())
}

#[laravel::test]
async fn pages_the_path_rules_do_not_cover_stay(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "README.md", &[("Demo", "Routing for your app.")]).await?;
    add(&version, "docs/page.html", &[("ガイド", JAPANESE)]).await?;
    add(&version, "site/de/routing.md", &[("Routing", "Pfade.")]).await?;

    run(&app, "library:prune-translations --apply", "freed 0 snippets").await;

    assert_eq!(Snippet::query().count().await?, 5);
    Ok(())
}

#[laravel::test]
async fn any_foreign_root_readme_keeps_the_translations(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "README.md", &[("Demo", "Routing for your app.")]).await?;
    add(&version, "README.rst", &[("ガイド", JAPANESE)]).await?;
    add(&version, "docs/de/routing.md", &[("Routing", "Pfade.")]).await?;

    run_noting(&app, "library:prune-translations --apply", "no English docs").await;

    assert_eq!(Snippet::query().count().await?, 5);
    Ok(())
}

#[laravel::test]
async fn a_foreign_changelog_takes_no_history_budget(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "CHANGELOG-2.md", &[("2.0.0", JAPANESE)]).await?;
    add_changelog(&version, "CHANGELOG.md", 40).await?;

    run(&app, "library:prune-history --apply", "freed 0 snippets").await;
    Ok(())
}

#[laravel::test]
async fn the_snippets_document_foreign_key_is_indexed(_app: Application) -> laravel::Result<()> {
    let columns = db::query!("SELECT indexdef FROM pg_indexes WHERE indexname = 'snippets_document_id_index'")
        .scalar::<String>()
        .await?
        .expect("the index");
    assert!(columns.ends_with("(document_id)"), "{columns}");
    Ok(())
}

#[laravel::test]
async fn a_dry_run_names_the_folders_that_would_lose_snippets(app: Application) -> laravel::Result<()> {
    let (_, version) = demo().await?;
    add(&version, "README.md", &[("Demo", "Routing for your app.")]).await?;
    add(&version, "docs/de/guide/a.md", &[("A", "Pfade."), ("B", "Pfade.")]).await?;
    add(&version, "docs/de/b.md", &[("C", "Pfade.")]).await?;
    add(&version, "README.ja.md", &[("D", "Routes.")]).await?;
    add_changelog(&version, "packages/a/CHANGELOG.md", 42).await?;

    run(&app, "library:prune-translations", "docs/de (3), the root (1)").await;
    run(&app, "library:prune-history", "packages/a (2)").await;
    Ok(())
}

#[laravel::test]
async fn only_a_listed_translation_folder_keeps_translations(app: Application) -> laravel::Result<()> {
    let (mut library, version) = demo().await?;
    update!(library {
        config: Some(serde_json::json!({ "folders": ["docs", "docs/de"] }))
    })
    .await?;
    add(&version, "README.md", &[("Demo", "Routing for your app.")]).await?;
    add(&version, "docs/de/routing.md", &[("Routing", "Pfade.")]).await?;
    add(&version, "docs/fr/routing.md", &[("Routing", "Chemins.")]).await?;

    run(&app, "library:prune-translations --apply", "freed 1 snippets").await;

    let expected = [
        "docs/de/routing.md: 1",
        "docs/routing.md: 2",
        "README.md: 1",
        "total: 4",
    ];
    assert_eq!(held(&version).await?, expected);
    Ok(())
}
