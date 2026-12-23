use laravel::db::Transaction;

/// Where a version comes from, and when its ref was last checked for a new commit.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("library_versions", |table| {
            table.string("source").default("operator");
            table.timestamp("checked_at").nullable();
            table.integer("check_failures").default(0);
        })
        .await?;
    tx.query("UPDATE library_versions SET source = 'default' WHERE is_default")
        .statement()
        .await?;
    Ok(())
}
