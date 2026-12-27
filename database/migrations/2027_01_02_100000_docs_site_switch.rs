use laravel::db::Transaction;

/// The operator's switch for a library's docs site, and the licence check recorded with it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.boolean("docs_site_enabled").default(false);
            table.text("docs_site_licence").nullable();
        })
        .await
}
