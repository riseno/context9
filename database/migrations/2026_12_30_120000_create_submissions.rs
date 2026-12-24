use laravel::db::Transaction;

/// Repositories users submit for indexing. A submitter is kept as their user id only, and an
/// account's deletion leaves its submissions without one. One open submission (`queued`,
/// `pending_review`, `approved`) per library ID.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("submissions", |table| {
            table.id();
            table.foreign_id("user_id").nullable().references("users").null_on_delete();
            table.string("repo_url");
            table.string("slug");
            table.string("state");
            table.text("reason").nullable();
            table.foreign_id("library_id").nullable().references("libraries").null_on_delete();
            table.foreign_id("reviewed_by").nullable().references("users").null_on_delete();
            table.timestamp("reviewed_at").nullable();
            table.timestamp("created_at").use_current();

            table.index(["user_id"]);
            table.index(["slug"]);
        })
        .await?;
    tx.query(
        "CREATE UNIQUE INDEX submissions_open_slug_unique ON submissions (slug)
         WHERE state IN ('queued', 'pending_review', 'approved')",
    )
    .statement()
    .await?;
    Ok(())
}
