use laravel::db::Transaction;

/// API keys, kept as the SHA-256 of the key and the first characters after `ctx9sk-` so their
/// owner can tell them apart; the key itself is shown once and never stored.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("api_keys", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.char("prefix").length(8);
            table.char("key_hash").length(64).unique();
            table.text("name").nullable();
            table.timestamp("last_used_at").nullable();
            table.timestamp("revoked_at").nullable();
            table.timestamp("created_at").use_current();

            table.index(["user_id"]);
        })
        .await
}
