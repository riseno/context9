use laravel::db::Transaction;

/// What GitHub said of a submitted repository when it was checked, for the operator who reviews
/// it; approval asks again.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("submissions", |table| {
            table.big_integer("stars").nullable();
            table.string("license").nullable();
        })
        .await
}
