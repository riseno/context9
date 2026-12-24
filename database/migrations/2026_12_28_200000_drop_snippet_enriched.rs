use laravel::db::Transaction;

/// LLM enrichment is gone (docs/eval/DECISIONS.md); its flag and partial index go with it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("snippets", |table| {
            table.drop_column("enriched");
        })
        .await
}
