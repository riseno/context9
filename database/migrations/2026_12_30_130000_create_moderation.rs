use laravel::db::Transaction;

/// What moderation keeps: reports (the reporter as their user id only, never an address),
/// takedowns (by library ID and by repository URL, so neither is indexed again), and how many of
/// each kind of agent-directed text the screen flagged in a library's served documentation.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("reports", |table| {
            table.id();
            table.foreign_id("user_id").nullable().references("users").null_on_delete();
            table.foreign_id("library_id").nullable().references("libraries").null_on_delete();
            table.string("slug");
            table.string("reason");
            table.text("text").nullable();
            table.timestamp("created_at").use_current();

            table.index(["created_at"]);
        })
        .await?;
    tx.schema()
        .create("takedowns", |table| {
            table.id();
            table.string("slug");
            table.string("repo_url");
            table.text("reason");
            table.text("requested_by");
            table.foreign_id("operator_id").nullable().references("users").null_on_delete();
            table.timestamp("created_at").use_current();

            table.index(["slug"]);
            table.index(["repo_url"]);
        })
        .await?;
    tx.schema()
        .create("library_flags", |table| {
            table.foreign_id("library_id").constrained().cascade_on_delete();
            table.string("kind");
            table.big_integer("count");

            table.unique(["library_id", "kind"]);
        })
        .await
}
