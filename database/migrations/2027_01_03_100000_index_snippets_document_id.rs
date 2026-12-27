use laravel::db::Connection;

/// Without it, every document a prune, a finalize or a removal deletes costs a scan of all of
/// `snippets` for the cascade. Built `CONCURRENTLY`, so writes go on while it builds.
pub async fn migrate(db: &Connection) -> laravel::Result<()> {
    // A build that failed leaves an invalid index behind.
    db.query("DROP INDEX CONCURRENTLY IF EXISTS snippets_document_id_index")
        .statement()
        .await?;
    db.schema()
        .alter("snippets", |table| {
            table.index("document_id").online();
        })
        .await
}
