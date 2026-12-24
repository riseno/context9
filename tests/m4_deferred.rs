//! The M4 review's deferred findings: m4 L3, L8, L9 and L10.

use app::models::Library;
use app::retrieval::trust;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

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
    Ok(())
}
