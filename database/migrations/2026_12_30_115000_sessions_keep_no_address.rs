use laravel::db::Transaction;

/// The framework's database session store writes ip_address and user_agent, but the privacy rule
/// is "Full client IPs appear in no log line and no table." This clears existing rows and adds a
/// trigger so the framework's writes keep working and nothing is stored.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Clear existing data
    tx.query("UPDATE sessions SET ip_address = NULL, user_agent = NULL")
        .statement()
        .await?;

    // Create a function that always returns NULL for these columns
    tx.query(
        "CREATE OR REPLACE FUNCTION sessions_keep_no_address() RETURNS TRIGGER AS $$
         BEGIN
           NEW.ip_address := NULL;
           NEW.user_agent := NULL;
           RETURN NEW;
         END;
         $$ LANGUAGE plpgsql",
    )
    .statement()
    .await?;

    // Drop the trigger if it exists and create it
    tx.query("DROP TRIGGER IF EXISTS sessions_keep_no_address_trigger ON sessions")
        .statement()
        .await?;

    tx.query(
        "CREATE TRIGGER sessions_keep_no_address_trigger
         BEFORE INSERT OR UPDATE ON sessions
         FOR EACH ROW
         EXECUTE FUNCTION sessions_keep_no_address()",
    )
    .statement()
    .await?;

    Ok(())
}
