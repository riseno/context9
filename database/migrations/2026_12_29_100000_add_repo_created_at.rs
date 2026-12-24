use laravel::db::Transaction;

/// When the library's repository was created on its host, an input of the trust score its owner
/// cannot set. Filled by the next index run.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.timestamp("repo_created_at").nullable();
        })
        .await
}
