use laravel::inertia;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::models::{KeyError, User, api_key};

#[laravel::input]
#[validate(authenticated)]
pub struct NewKey {
    #[validate(max_length(100))]
    pub name: Option<String>,
}

/// `POST /account/keys`: makes a key and shows it on the account page, once, as flash data.
pub async fn store(Authenticated(user): Authenticated<User>, Valid(form): Valid<NewKey>) -> laravel::Result<Redirect> {
    let plaintext = match api_key::issue(&user, form.name.as_deref()).await {
        Ok((plaintext, _)) => plaintext,
        Err(error) => match error.downcast_ref::<KeyError>() {
            Some(refused) => invalid!(key => refused.to_string()),
            None => return Err(error),
        },
    };
    inertia::flash("newKey", plaintext)?;

    Ok(Redirect::to("/account"))
}

/// `DELETE /account/keys/{id}`: revokes one of the user's keys; another user's is not found.
pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<u64>) -> laravel::Result<Redirect> {
    if !api_key::revoke(user.id, id).await? {
        return Err(laravel::abort(404));
    }

    Ok(Redirect::to("/account"))
}
