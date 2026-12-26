use laravel::db::Transaction;

/// A library's documentation site, and the folder of the repository a version is indexed from.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("libraries", |table| {
            table.string("docs_url").length(500).nullable();
        })
        .await?;
    tx.schema()
        .alter("library_versions", |table| {
            table.string("docs_folder").length(300).nullable();
        })
        .await
}
