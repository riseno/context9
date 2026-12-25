//! The M4 review's deferred findings: m4 L3, L8, L9 and L10.

mod support;

use app::config::retrieval::Retrieval;
use app::ingest::register;
use app::ingest::source;
use app::models::{Library, LibraryKind, LibraryOrigin, LibraryVersion, VersionState};
use app::observability::ops;
use app::retrieval::rank::{self, Ranked};
use app::retrieval::trust;
use app::workflows::{self, IndexLibraryVersion};
use context9_core::ContextSnippet;
use context9_parser::Format;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use support::git::Repo;

/// m4 L3: one library removed mid-run left every later one unscored until the next day.
#[laravel::test]
async fn recompute_all_continues_past_a_failing_library(_app: Application) -> laravel::Result<()> {
    for slug in ["/acme/first", "/acme/middle", "/acme/last"] {
        create!(Library::factory() { slug, stars: 500 }).await?;
    }
    db::query!(
        "CREATE FUNCTION delete_middle() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN DELETE FROM libraries WHERE slug = '/acme/middle'; RETURN NULL; END $$"
    )
    .statement()
    .await?;
    db::query!(
        "CREATE TRIGGER delete_middle AFTER UPDATE ON libraries FOR EACH ROW
         WHEN (NEW.slug = '/acme/first') EXECUTE FUNCTION delete_middle()"
    )
    .statement()
    .await?;

    assert_eq!(trust::recompute_all().await?, 2);
    for slug in ["/acme/first", "/acme/last"] {
        let library = Library::first_where(Library::slug.eq(slug)).await?.expect(slug);
        assert!(library.trust_score.is_some(), "{slug} is scored");
    }
    assert_eq!(
        ops::snapshot().await?.trust_failures,
        1,
        "the operator sees the one it skipped"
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

/// m4 L9: an additive 0.02 put a requested-language snippet ranked 100th above a first place.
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

/// m4 L10: a root `conf.py` naming `.txt` made every `.txt` of the repository reST. It now counts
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

/// Wake-up jobs stay in the `jobs` table.
fn database_queue() -> Application {
    app::testing::configure()
        .with_env("QUEUE_CONNECTION", "database")
        .create()
}

/// m4 L8: `workflow:recover` runs only once both index queues are idle, as it gives a run whose
/// wake-up is still queued a second advance (the framework's recover wakes every overdue run, and
/// has no per-queue option). When this second advance is gone after an upgrade, the gate can go.
#[laravel::test(app = database_queue)]
async fn recover_waits_for_idle_queues_as_it_doubles_a_queued_wake_up(app: Application) -> laravel::Result<()> {
    let library = create!(Library::factory() { origin: LibraryOrigin::OnDemand }).await?;
    let version = create!(LibraryVersion::factory() { library: &library, state: VersionState::Queued }).await?;
    IndexLibraryVersion::new(version.id)
        .start_once(LibraryOrigin::OnDemand)
        .await?;
    app.travel(10.minutes());
    assert!(!workflows::indexing_queue_idle().await?, "the gate holds recover back");

    app.command("workflow:recover").await.assert_successful();

    app.assert_database_count("jobs", 2).await;
    Ok(())
}
