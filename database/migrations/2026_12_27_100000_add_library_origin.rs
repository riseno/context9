use laravel::db::Transaction;

/// Who added a library; on-demand libraries are counted and listed by state.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.string("origin").default("operator");
            table.index(["origin", "state"]);
        })
        .await
}
