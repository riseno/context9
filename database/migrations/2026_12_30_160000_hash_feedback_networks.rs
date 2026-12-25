use laravel::db::Transaction;

use crate::models::feedback;

/// Ratings stored before milestone 5 named their client's network; they keep its keyed hash, as
/// newer ones do. The key is `APP_KEY`'s, so the database cannot do this in SQL alone.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    feedback::hash_stored_networks(tx).await
}
