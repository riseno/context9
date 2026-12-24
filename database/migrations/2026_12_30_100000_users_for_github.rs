use laravel::db::Transaction;

/// Users sign in with GitHub and are kept as the GitHub id and login, with the account's creation
/// date for the key waiting period; the scaffold's name, email and password go. No user existed
/// when this was written, so it refuses to run over any rather than drop what they hold.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let users = tx
        .query("SELECT COUNT(*) FROM users")
        .scalar::<i64>()
        .await?
        .unwrap_or(0);
    if users > 0 {
        return Err(laravel::Error::msg(format!(
            "`users` holds {users} row(s), and this migration recreates it for GitHub logins: move or delete them first"
        )));
    }

    tx.schema().drop("users").await?;
    tx.schema()
        .create("users", |table| {
            table.id();
            table.big_integer("github_id").unique();
            table.text("login");
            table.timestamp("github_created_at").nullable();
            // `Authenticatable` reads a password; a GitHub login never has one.
            table.string("password").nullable();
            table.remember_token();
            table.timestamps();
        })
        .await
}
