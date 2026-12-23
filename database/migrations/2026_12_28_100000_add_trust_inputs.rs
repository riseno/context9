use laravel::db::Transaction;

/// How an on-demand library was found, and its eval score, both inputs of what agents see of it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.string("found_via").default("operator");
            table.double("benchmark_score").nullable();
        })
        .await
}
