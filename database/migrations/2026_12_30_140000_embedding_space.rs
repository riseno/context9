use laravel::db::{self, Transaction};

use crate::config::embeddings::Embeddings;

/// A deployment may change its embedding model or vector size: `snippets.embedding` takes vectors
/// of any length (a catalog change, no rewrite), so old and new generations sit side by side, and
/// each version records the embedding space of its served generation. Run before changing the
/// embedding config, so the vectors already stored are labelled with the space that made them.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.query("ALTER TABLE snippets ALTER COLUMN embedding TYPE vector")
        .statement()
        .await?;
    tx.schema()
        .alter("library_versions", |table| {
            table.text("embedding_space").nullable();
        })
        .await?;
    backfill().await
}

/// Labels each served version with the configured space when its served generation's vectors are
/// `EMBEDDINGS_DIMENSIONS` long, else `legacy@<length>`, which no configuration's space equals; a
/// version with no vectors stays unlabelled. Every vector was 768 long before this migration.
pub async fn backfill() -> laravel::Result<()> {
    let config = Embeddings::current();
    let (space, dimensions) = (config.space(), i64::try_from(config.dimensions)?);
    db::query!(
        "UPDATE library_versions v SET embedding_space = (
             SELECT CASE WHEN vector_dims(s.embedding) = {dimensions} THEN {space}
                         ELSE 'legacy@' || vector_dims(s.embedding) END
             FROM snippets s
             WHERE s.library_version_id = v.id AND s.generation = v.generation AND s.embedding IS NOT NULL
             LIMIT 1)
         WHERE v.generation > 0"
    )
    .update()
    .await?;
    Ok(())
}
