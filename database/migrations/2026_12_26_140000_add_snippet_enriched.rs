use laravel::db::Transaction;

/// Whether a model wrote the snippet's title and description; another snippet with the same
/// content copies them through the partial index instead of asking again.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("snippets", |table| {
            table.boolean("enriched").default(false);
        })
        .await?;
    tx.query("CREATE INDEX snippets_enriched_content_hash_index ON snippets (content_hash) WHERE enriched")
        .statement()
        .await?;
    Ok(())
}
