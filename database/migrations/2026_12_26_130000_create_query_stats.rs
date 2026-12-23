use laravel::db::Transaction;

/// Queries served per library per day, for refresh tiers. No query text is kept.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("query_stats", |table| {
            table.id();
            table.foreign_id("library_id").constrained().cascade_on_delete();
            table.date("day");
            table.big_integer("queries").default(0);

            table.unique(["library_id", "day"]);
        })
        .await
}
