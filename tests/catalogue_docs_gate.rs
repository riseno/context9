mod support;

use app::ingest::{git, refresh};
use app::models::{Library, LibraryVersion};
use app::workflows::IndexLibraryVersion;
use laravel::model::{create, update};
use laravel::testing::prelude::*;
use support::fake_embeddings;
use support::git::{Repo, rev_parse};

fn docs_repo() -> Repo {
    Repo::new(&[
        ("README.md", "# Demo\n\nA demo library."),
        (
            "docs/a.md",
            "# A\n\nDefine routes with closures and handlers in your app.",
        ),
        ("src/lib.rs", "pub fn one() {}"),
    ])
}

async fn version_of(url: &str, docs_folder: Option<&str>) -> laravel::Result<LibraryVersion> {
    let library = create!(Library {
        slug: "/acme/demo",
        title: "demo",
        description: "",
        repo_url: url
    })
    .await?;
    let mut version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        is_default: true
    })
    .await?;
    update!(version {
        docs_folder: docs_folder.map(str::to_owned)
    })
    .await?;
    Ok(version)
}

async fn docs_oid_of(repo: &Repo) -> laravel::Result<String> {
    let checkout = git::clone_shallow(&repo.url(), None).await?;
    git::docs_oid(&checkout.dir, None).await
}

#[laravel::test]
async fn docs_moved_table(_app: Application) -> laravel::Result<()> {
    let mut version = version_of("https://github.com/acme/demo", None).await?;
    version.commit_sha = Some("indexed".to_owned());
    version.docs_oid = Some("aaa".to_owned());
    assert!(!refresh::docs_moved(&version, "head", Some("aaa")));
    assert!(refresh::docs_moved(&version, "head", Some("bbb")));
    assert!(refresh::docs_moved(&version, "head", None));
    version.docs_oid = None;
    assert!(refresh::docs_moved(&version, "head", Some("aaa")));
    assert!(refresh::docs_moved(&version, "head", None));
    // The indexed commit is still the head, so nothing can have moved.
    assert!(!refresh::docs_moved(&version, "indexed", Some("aaa")));
    Ok(())
}

#[test]
fn the_digest_covers_only_documentation_when_there_is_a_docs_directory() {
    let base = [
        ("blob", "README.md", "r1"),
        ("tree", "Docs", "d1"),
        ("blob", "context7.json", "c1"),
        ("blob", "Cargo.toml", "m1"),
        ("blob", "requirements.txt", "q1"),
        ("blob", "CMakeLists.txt", "k1"),
        ("tree", "src", "s1"),
    ];
    let digest = |root: &str, entries: &[(&str, &str, &str)]| {
        git::docs_digest(root, entries.iter().map(|&(kind, name, oid)| (name, kind, oid)))
    };
    let with = |name: &str, oid: &'static str| {
        let mut entries = base;
        entries.iter_mut().find(|entry| entry.1 == name).unwrap().2 = oid;
        digest("root2", &entries)
    };
    let first = digest("root1", &base);
    let mut reversed = base;
    reversed.reverse();
    assert_eq!(digest("root1", &reversed), first);
    assert_eq!(with("Cargo.toml", "m2"), first);
    assert_eq!(with("src", "s2"), first);
    assert_eq!(with("requirements.txt", "q2"), first);
    assert_eq!(with("CMakeLists.txt", "k2"), first);
    assert_ne!(with("README.md", "r2"), first);
    assert_ne!(with("Docs", "d2"), first);
    assert_ne!(with("context7.json", "c2"), first);
    let licensed = |oid| digest("root", &[("tree", "docs", "d1"), ("blob", "LICENSE", oid)]);
    assert_ne!(licensed("l1"), licensed("l2"));
    // A file named like a docs directory is not one: the whole tree counts.
    assert_eq!(
        digest("root1", &[("blob", "docs", "x"), ("tree", "src", "s1")]),
        "root1"
    );
    assert_eq!(digest("root1", &[("blob", "README.md", "r1")]), "root1");
}

#[laravel::test]
async fn finalized_run_records_the_docs_oid(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_of(&repo.url(), Some("docs")).await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.docs_oid, Some(rev_parse(&repo.path, "HEAD:docs")));
    Ok(())
}

#[laravel::test]
async fn an_unchanged_run_records_a_missing_docs_oid(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let mut version = version_of(&repo.url(), None).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    let expected = Some(docs_oid_of(&repo).await?);
    version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.docs_oid, expected);
    update!(version {
        docs_oid: None::<String>
    })
    .await?;

    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!((version.generation, version.docs_oid), (1, expected));
    Ok(())
}

#[laravel::test]
async fn a_commit_outside_docs_leaves_the_docs_oid_unchanged(_app: Application) -> laravel::Result<()> {
    let repo = docs_repo();
    let before = docs_oid_of(&repo).await?;
    repo.advance(&[("src/lib.rs", "pub fn two() {}")]);
    assert_eq!(docs_oid_of(&repo).await?, before);
    repo.advance(&[("docs/a.md", "# A\n\nChanged.")]);
    assert_ne!(docs_oid_of(&repo).await?, before);
    Ok(())
}

#[laravel::test]
async fn a_withdrawn_version_forgets_its_docs_oid(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_of(&repo.url(), None).await?;
    app.workflow(IndexLibraryVersion::new(version.id))
        .await
        .assert_completed();
    repo.advance(&[("context9.json", r#"{"disallow": true}"#)]);

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!((version.commit_sha, version.docs_oid), (None, None));
    Ok(())
}

#[laravel::test]
async fn a_docs_folder_removed_upstream_reports_no_documentation(app: Application) -> laravel::Result<()> {
    let _http = fake_embeddings();
    let repo = docs_repo();
    let version = version_of(&repo.url(), Some("gone")).await?;

    app.workflow(IndexLibraryVersion::new(version.id)).await.assert_failed();

    let version = LibraryVersion::find_or_fail(version.id).await?;
    assert_eq!(version.error.as_deref(), Some("no documentation files found"));
    Ok(())
}
