use laravel::db::Transaction;

/// When a run last moved: its start, each batch its embedding saves, its end. The on-demand
/// status reads it, so a long run is not reported as stopped.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("index_runs", |table| {
            table.timestamp("updated_at").nullable();
        })
        .await
}
