use app::catalogue::packages;
use app::models::{Library, LibraryPackage, LibraryState, Takedown};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

async fn library(slug: &str, state: LibraryState) -> laravel::Result<Library> {
    create!(Library::factory() {
        slug: slug,
        repo_url: format!("https://github.com{slug}"),
        state: state,
    })
    .await
}

/// A seed list naming two packages for one repository, a Go subfolder module and a PyPI name for
/// another, and a repository that is no library.
fn list(test: &str) -> String {
    let entry = |repo: &str, registries: serde_json::Value| json!({ "repo": repo, "registries": registries, "license": "MIT", "stars": 2000 });
    let list = json!({ "generated": "2026-12-30", "entries": [
        entry("acme/js", json!([
            { "registry": "npm", "name": "@acme/a", "rank": 1 },
            { "registry": "npm", "name": "@acme/b", "rank": 2 },
        ])),
        entry("acme/mono", json!([
            { "registry": "go", "name": "github.com/acme/mono/v2/sub", "rank": 1 },
            { "registry": "pypi", "name": "Acme_Mono..Py", "rank": 2 },
        ])),
        entry("acme/absent", json!([{ "registry": "npm", "name": "absent", "rank": 3 }])),
    ]});
    let path = std::env::temp_dir().join(format!("context9-packages-{}-{test}.json", std::process::id()));
    std::fs::write(&path, list.to_string()).unwrap();
    path.display().to_string()
}

async fn rows() -> laravel::Result<Vec<(u64, String, String)>> {
    let mut rows: Vec<_> = LibraryPackage::query()
        .get()
        .await?
        .into_iter()
        .map(|row| (row.library_id, row.registry, row.name))
        .collect();
    rows.sort();
    Ok(rows)
}

#[laravel::test]
async fn backfill_maps_entries_to_libraries(app: Application) -> laravel::Result<()> {
    let js = library("/acme/js", LibraryState::Active).await?.id;
    let mono = library("/acme/mono", LibraryState::Active).await?.id;

    app.command(&format!("catalogue:packages --file {}", list("maps")))
        .await
        .assert_successful()
        .assert_output_contains("4 added.");

    let row = |id: u64, registry: &str, name: &str| (id, registry.to_owned(), name.to_owned());
    assert_eq!(
        rows().await?,
        [
            row(js, "npm", "@acme/a"),
            row(js, "npm", "@acme/b"),
            row(mono, "go", "github.com/acme/mono/v2/sub"),
            row(mono, "pypi", "acme-mono-py"),
        ]
    );
    let found = packages::libraries_for("pypi", "ACME.mono_-py").await?;
    assert_eq!(found.iter().map(|library| library.id).collect::<Vec<_>>(), [mono]);
    assert!(packages::libraries_for("npm", "absent").await?.is_empty());
    Ok(())
}

#[laravel::test]
async fn backfill_is_idempotent_and_dry_run_writes_nothing(app: Application) -> laravel::Result<()> {
    library("/acme/js", LibraryState::Active).await?;
    let file = list("idempotent");

    app.command(&format!("catalogue:packages --file {file} --dry-run"))
        .await
        .assert_successful()
        .assert_output_contains("2 would be added.");
    assert!(rows().await?.is_empty());

    app.command(&format!("catalogue:packages --file {file}"))
        .await
        .assert_successful()
        .assert_output_contains("2 added.");
    app.command(&format!("catalogue:packages --file {file}"))
        .await
        .assert_successful()
        .assert_output_contains("0 added.");
    app.command(&format!("catalogue:packages --file {file} --dry-run"))
        .await
        .assert_successful()
        .assert_output_contains("0 would be added.");
    assert_eq!(rows().await?.len(), 2);
    Ok(())
}

#[laravel::test]
async fn takedown_listed_library_is_not_returned(_app: Application) -> laravel::Result<()> {
    let kept = library("/acme/kept", LibraryState::Active).await?;
    let taken = library("/acme/taken", LibraryState::Active).await?;
    let disallowed = library("/acme/disallowed", LibraryState::Disallowed).await?;
    for library in [&kept, &taken, &disallowed] {
        packages::record(library.id, "npm", "shared").await?;
    }
    create!(Takedown {
        slug: "/acme/taken",
        repo_url: "https://github.com/acme/taken",
        reason: "asked",
        requested_by: "an issue",
        operator_id: None,
    })
    .await?;

    let found = packages::libraries_for("npm", "shared").await?;
    assert_eq!(found.iter().map(|library| library.id).collect::<Vec<_>>(), [kept.id]);
    Ok(())
}
