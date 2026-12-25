use laravel::auth::Auth;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde::Serialize;

use super::submissions;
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

/// Revoked keys stay, so only the newest are listed.
const REVOKED_SHOWN: u64 = 20;

#[laravel::input]
#[validate(authenticated)]
pub struct Deletion {
    /// The user's login, typed to confirm.
    #[validate(required, max_length(100))]
    login: String,
}

/// `GET /account`: the user's active keys (at most 3), then their newest revoked ones, and their
/// newest submissions. The page holds a new key once, so no cache keeps it, the browser's history
/// encrypts it, and logging out clears that history.
pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let user_keys = || {
        ApiKey::query()
            .filter(ApiKey::user_id.eq(user.id))
            .order_by(ApiKey::id.desc())
    };
    let mut listed = user_keys().filter(ApiKey::revoked_at.is_null()).get().await?;
    listed.extend(
        user_keys()
            .filter(ApiKey::revoked_at.is_not_null())
            .limit(REVOKED_SHOWN)
            .get()
            .await?,
    );
    let keys: Vec<Key> = listed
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
            submissions => submissions::listed(&user).await?,
            canMakeKeys => user.old_enough_for_keys(),
            mayMakeKeysAt => user.may_make_keys_at(),
        },
    )
    .encrypt_history(true)
    .with_header("cache-control", "no-store"))
}

/// `POST /account/delete`, once the user types their login: one statement deletes the row, and the
/// foreign keys delete its keys and clear the user from submissions and reports, so a key answers
/// `401` from the next request. The GitHub account's daily counts stay, so signing in anew lifts
/// nothing.
pub async fn destroy(
    auth: Auth<User>,
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<Deletion>,
) -> laravel::Result<Redirect> {
    if form.login != user.login {
        invalid!(login => format!("Type {} to delete this account.", user.login));
    }
    user.delete().await?;
    // The row is gone, so there is no remember token to rotate, and every other session of the
    // user finds nobody.
    auth.logout_current_device().await?;
    inertia::clear_history()?;
    inertia::flash("status", "Your account is deleted, and its keys no longer work.")?;

    Ok(Redirect::to("/"))
}
