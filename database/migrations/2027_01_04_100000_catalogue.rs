use laravel::db::Transaction;

/// What keeps the catalogue current by itself: the packages each library ships as, how far each
/// registry feed was read, the repositories discovery found, and each day's counts.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("library_packages", |table| {
            table.id();
            table.foreign_id("library_id").constrained().cascade_on_delete();
            table.string("registry");
            table.string("name");
            table.string("last_seen_version").nullable();

            table.unique(["registry", "name", "library_id"]);
            table.index(["library_id"]);
        })
        .await?;
    tx.schema()
        .create("feed_cursors", |table| {
            table.string("feed").primary();
            table.text("cursor").nullable();
            table.string("etag").nullable();
            table.integer("failures").default(0);
            table.timestamp("updated_at").use_current();
        })
        .await?;
    tx.schema()
        .create("catalogue_candidates", |table| {
            table.string("repo").primary();
            table.jsonb("registries");
            table.string("license");
            table.big_integer("stars");
            table.double("sort_key");
            table.string("status");
            table.string("reason").nullable();
            table.timestamp("decided_at");
            table.timestamp("retry_after").nullable();
        })
        .await?;
    tx.schema()
        .create("catalogue_counters", |table| {
            table.date("day");
            table.string("name");
            table.big_integer("count");

            table.primary(["day", "name"]);
        })
        .await?;
    tx.schema()
        .alter("libraries", |table| {
            table.timestamp("quiet_since").nullable();
            table.integer("out_of_list_runs").default(0);
        })
        .await?;
    tx.schema()
        .alter("library_versions", |table| {
            table.string("docs_oid").nullable();
            table.timestamp("scanned_at").nullable();
            table.timestamp("read_at").nullable();
        })
        .await
}
