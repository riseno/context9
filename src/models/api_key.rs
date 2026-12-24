use laravel::db;
use laravel::model::{create, model, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::models::User;

/// What every key starts with, so a key is told apart from another service's bearer token.
pub const PREFIX: &str = "ctx9sk-";
const MAX_ACTIVE: u64 = 3;

/// A user's API key. Only the key's SHA-256 is kept: the key is 256 random bits, so a slow hash
/// would add nothing.
#[model]
pub struct ApiKey {
    pub id: u64,
    pub user_id: u64,
    /// The key's first 8 characters after `ctx9sk-`, for its owner to tell keys apart.
    pub prefix: String,
    #[serde(skip)]
    pub key_hash: String,
    pub name: Option<String>,
    pub last_used_at: Option<Timestamp>,
    pub revoked_at: Option<Timestamp>,
    pub created_at: Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("You have {MAX_ACTIVE} active keys: revoke one to make another.")]
    TooMany,
    #[error("A GitHub account must be 30 days old to make a key.")]
    AccountTooYoung,
}

/// Makes `user` a key and returns it, the only time it is seen, with its row.
pub async fn issue(user: &User, name: Option<&str>) -> laravel::Result<(String, ApiKey)> {
    if !user.old_enough_for_keys() {
        return Err(KeyError::AccountTooYoung.into());
    }
    // 43 letters and digits hold 256 bits, as 32 bytes in base64url do.
    let secret = laravel::str::random(43);
    let plaintext = format!("{PREFIX}{secret}");
    let user_id = user.id;
    let key = db::transaction(async |_| {
        // Two requests at once must not both pass the cap; the lock ends with the transaction.
        db::query!("SELECT pg_advisory_xact_lock(hashtextextended('context9.api_keys.' || {user_id}, 0))")
            .statement()
            .await?;
        let active = ApiKey::query()
            .filter(ApiKey::user_id.eq(user_id) & ApiKey::revoked_at.is_null())
            .count()
            .await?;
        if active >= MAX_ACTIVE {
            return Err(KeyError::TooMany.into());
        }
        create!(ApiKey {
            user_id,
            prefix: &secret[..8],
            key_hash: hash(&plaintext),
            name: name.map(str::to_owned),
        })
        .await
    })
    .await?;
    Ok((plaintext, key))
}

/// Revokes the user's key; false when the user has no key of that id.
pub async fn revoke(user_id: u64, key_id: u64) -> laravel::Result<bool> {
    let Some(mut key) = ApiKey::first_where(ApiKey::id.eq(key_id) & ApiKey::user_id.eq(user_id)).await? else {
        return Ok(false);
    };
    if key.revoked_at.is_none() {
        update!(key {
            revoked_at: laravel::now()
        })
        .await?;
    }
    Ok(true)
}

/// The active key `token` is and its owner, marking the key used at most once an hour.
pub async fn find_active(token: &str) -> laravel::Result<Option<(ApiKey, User)>> {
    let Some(mut key) = ApiKey::first_where(ApiKey::key_hash.eq(hash(token)) & ApiKey::revoked_at.is_null()).await?
    else {
        return Ok(None);
    };
    let Some(user) = User::find(key.user_id).await? else {
        return Ok(None);
    };
    if key.last_used_at.is_none_or(|used| used.plus(1.hour()).is_past()) {
        update!(key {
            last_used_at: laravel::now()
        })
        .await?;
    }
    Ok(Some((key, user)))
}

fn hash(token: &str) -> String {
    hex::encode(Sha256::digest(token))
}
