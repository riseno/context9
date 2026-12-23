mod support;

use app::ingest::register;
use app::ingest::source::{self, Fetch};
use app::models::LibraryKind;
use context9_parser::{Format, ParseOptions, SnippetKind};
use laravel::testing::prelude::*;
use support::git::Repo;

const DB_TXT: &str = "Databases\n=========\n\nConnect with the ``DATABASES`` setting.\n\n.. code-block:: python\n\n    DATABASES = {\"default\": {}}\n";

async fn fetch(repo: &Repo) -> laravel::Result<Fetch> {
    let name = format!("acme/demo-{}", laravel::str::ulid().to_string().to_lowercase());
    let registered = register::register(LibraryKind::Git, &name, None, Some(&repo.url()))
        .await
        .expect("registered");
    source::fetch(&registered.library, &registered.version).await
}

fn paths(fetch: &Fetch) -> Vec<&str> {
    fetch.files.iter().map(|file| file.path.as_str()).collect()
}

#[laravel::test]
async fn sphinx_conf_with_txt_suffix_makes_txt_docs(_app: Application) -> laravel::Result<()> {
    for suffix in [
        "source_suffix = \".txt\"",
        "source_suffix = [\".rst\", \".txt\"]",
        "source_suffix = {\n    \".txt\": \"restructuredtext\",\n}",
    ] {
        let repo = Repo::new(&[
            ("README.md", "# Demo\n\nA demo."),
            ("docs/conf.py", &format!("project = 'demo'\n{suffix}\n")),
            ("docs/topics/db.txt", DB_TXT),
            ("requirements.txt", "django\n"),
        ]);

        let fetch = fetch(&repo).await?;

        assert_eq!(paths(&fetch), ["README.md", "docs/topics/db.txt"], "{suffix}");
        let file = &fetch.files[1];
        assert_eq!(file.format, Format::Rst, "{suffix}");
        let text = std::fs::read_to_string(&file.abs)?;
        let parsed = context9_parser::parse(file.format, &file.path, &text, &ParseOptions::default());
        assert!(
            parsed.snippets.iter().any(|snippet| snippet.kind == SnippetKind::Code),
            "{suffix}: {:?}",
            parsed.snippets
        );
    }
    Ok(())
}

#[laravel::test]
async fn conf_without_txt_leaves_txt_alone(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[
        ("docs/conf.py", "source_suffix = \".rst\"\n"),
        ("docs/index.rst", "Demo\n====\n\nThe docs.\n"),
        ("docs/notes.txt", DB_TXT),
    ]);

    assert_eq!(paths(&fetch(&repo).await?), ["docs/index.rst"]);
    Ok(())
}

#[laravel::test]
async fn index_txt_that_looks_like_rst_marks_the_docs_root(_app: Application) -> laravel::Result<()> {
    let repo = Repo::new(&[
        ("docs/index.txt", "Demo\n====\n\n.. toctree::\n\n   topics/db\n"),
        ("docs/topics/db.txt", DB_TXT),
        ("other/a.txt", DB_TXT),
    ]);

    assert_eq!(paths(&fetch(&repo).await?), ["docs/index.txt", "docs/topics/db.txt"]);

    let plain = Repo::new(&[
        ("README.md", "# Demo\n\nA demo."),
        ("doc/index.txt", "Just some notes, not reStructuredText.\n"),
        ("doc/b.txt", DB_TXT),
    ]);
    assert_eq!(paths(&fetch(&plain).await?), ["README.md"]);
    Ok(())
}

#[laravel::test]
async fn hostile_conf_is_ignored(_app: Application) -> laravel::Result<()> {
    let huge = format!("source_suffix = \".txt\"\n{}", "# padding\n".repeat(500_000));
    let binary = "source_suffix = \".txt\"\n\0\0\u{1}binary";
    for repo in [
        Repo::new(&[
            ("README.md", "# Demo\n\nA demo."),
            ("docs/conf.py", &huge),
            ("docs/a.txt", DB_TXT),
        ]),
        Repo::new(&[
            ("README.md", "# Demo\n\nA demo."),
            ("docs/conf.py", binary),
            ("docs/a.txt", DB_TXT),
        ]),
        Repo::with_symlinks(
            &[("README.md", "# Demo\n\nA demo."), ("docs/a.txt", DB_TXT)],
            &[("docs/conf.py", "/etc/passwd")],
        ),
    ] {
        let fetch = fetch(&repo).await?;

        assert_eq!(paths(&fetch), ["README.md"]);
        assert!(
            fetch.warnings.iter().any(|warning| warning.contains("docs/conf.py")),
            "{:?}",
            fetch.warnings
        );
    }
    Ok(())
}
