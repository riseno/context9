use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("library_versions", |table| {
            table.boolean("fallback").default(false);
        })
        .await
}
