use app::models::{Document, Library, LibraryVersion, Snippet, VersionState};
use laravel::db::{self, Vector};
use laravel::model::create;
use laravel::testing::prelude::*;

#[laravel::test]
async fn library_version_defaults_to_generation_zero(_app: Application) -> laravel::Result<()> {
    let library = Library::factory().create().await?;
    let version = LibraryVersion::factory()
        .for_(LibraryVersion::library, &library)
        .create()
        .await?;

    assert_eq!(version.generation, 0);
    assert_eq!(version.state, VersionState::Queued);
    Ok(())
}

#[laravel::test]
async fn slug_is_unique(_app: Application) -> laravel::Result<()> {
    create!(Library::factory() { slug: "/acme/docs" }).await?;
    let duplicate = create!(Library::factory() { slug: "/acme/docs" }).await;

    assert!(duplicate.is_err_and(|error| db::is_unique_violation(&error)));
    Ok(())
}

#[laravel::test]
async fn deleting_a_library_cascades(app: Application) -> laravel::Result<()> {
    let library = Library::factory().create().await?;
    let version = LibraryVersion::factory()
        .for_(LibraryVersion::library, &library)
        .create()
        .await?;
    let document = Document::factory()
        .for_(Document::library_version, &version)
        .create()
        .await?;
    Snippet::factory()
        .for_(Snippet::library_version, &version)
        .for_(Snippet::document, &document)
        .create()
        .await?;

    library.delete().await?;

    app.assert_database_empty("library_versions").await;
    app.assert_database_empty("documents").await;
    app.assert_database_empty("snippets").await;
    Ok(())
}

#[laravel::test]
async fn snippet_embedding_round_trips(_app: Application) -> laravel::Result<()> {
    let embedding: Vec<f32> = (0..768).map(|i| i as f32 / 768.0).collect();
    let snippet = create!(Snippet::factory() { embedding: Vector::from(embedding.clone()) }).await?;

    let stored = Snippet::find_or_fail(snippet.id).await?;
    assert_eq!(stored.embedding.map(Vec::from), Some(embedding));
    Ok(())
}

#[laravel::test]
async fn tsv_is_generated(_app: Application) -> laravel::Result<()> {
    create!(Snippet::factory() { title: "Routing basics" }).await?;

    let hits = db::query!("SELECT count(*) FROM snippets WHERE tsv @@ websearch_to_tsquery('english', 'routing')")
        .scalar::<i64>()
        .await?;
    assert_eq!(hits, Some(1));
    Ok(())
}

#[laravel::test]
async fn new_columns_default_to_none(_app: Application) -> laravel::Result<()> {
    let version = LibraryVersion::factory().create().await?;
    let library = Library::find_or_fail(version.library_id).await?;

    assert_eq!(library.docs_url, None);
    assert_eq!(version.docs_folder, None);
    Ok(())
}
