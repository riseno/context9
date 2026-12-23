use laravel::db::Transaction;

/// The SHA-256 of the embedding model and the text a snippet's vector was computed from, so
/// another snippet with the same hash can take its vector instead of embedding again.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("snippets", |table| {
            table.string("embed_hash").length(64).nullable();
            table.index(["embed_hash"]);
        })
        .await
}
