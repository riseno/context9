use laravel::db::Transaction;

/// Agents' ratings of a library's documentation. Anonymous: the client network is kept only as a
/// keyed hash, for counting a network's ratings once, and no query text is kept.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("feedback", |table| {
            table.id();
            table.foreign_id("library_id").constrained().cascade_on_delete();
            table.small_integer("score");
            table.string("issue").nullable();
            table.string("tool").nullable();
            table.text("comment");
            table.string("client");
            table.string("network");
            table.timestamp("created_at").use_current();

            table.index(["library_id", "created_at"]);
        })
        .await
}
