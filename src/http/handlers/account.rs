use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::models::{ApiKey, User};

/// A key as its owner sees it: never the key or its hash.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Key {
    id: u64,
    prefix: String,
    name: Option<String>,
    created_at: Timestamp,
    last_used_at: Option<Timestamp>,
    revoked: bool,
}

/// `GET /account`: the user's keys. The page is encrypted in the browser's history, as it holds a
/// new key once, and logging out clears that history.
pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let keys: Vec<Key> = ApiKey::query()
        .filter(ApiKey::user_id.eq(user.id))
        .order_by(ApiKey::id.desc())
        .get()
        .await?
        .into_iter()
        .map(|key| Key {
            id: key.id,
            prefix: key.prefix,
            name: key.name,
            created_at: key.created_at,
            last_used_at: key.last_used_at,
            revoked: key.revoked_at.is_some(),
        })
        .collect();

    Ok(inertia::render(
        "Account",
        props! {
            login => &user.login,
            keys,
            canMakeKeys => user.old_enough_for_keys(),
            mayMakeKeysAt => user.may_make_keys_at(),
        },
    )
    .encrypt_history(true))
}
