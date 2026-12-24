use laravel::auth::Auth;
use laravel::auth::social::{self, Provider};
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::models::User;

pub async fn redirect() -> laravel::Result<Redirect> {
    social::redirect(Provider::GITHUB)
}

/// Signs the GitHub user in, making their account on the first login and refreshing the login
/// (GitHub lets it change) on each. The token and the rest of the profile end here.
pub async fn callback(auth: Auth<User>) -> laravel::Result<Redirect> {
    let profile = match social::user(Provider::GITHUB).await {
        Ok(profile) => profile,
        Err(social::Error::Denied) => {
            return Ok(Redirect::to("/").with("status", "GitHub login was cancelled."));
        }
        Err(error) => return Err(error.into()),
    };
    let (Ok(github_id), Some(login)) = (profile.id.parse::<i64>(), profile.nickname) else {
        return Err(social::Error::Provider("GitHub's profile has no numeric id or no login".to_owned()).into());
    };
    let github_created_at = profile.raw["created_at"]
        .as_str()
        .and_then(|created| created.parse::<Timestamp>().ok());

    let user = User::update_or_create(
        User::github_id.eq(github_id),
        create!(User {
            login,
            github_created_at,
            ..
        }),
    )
    .await?;
    auth.login(&user).remember(false).await?;

    Ok(Redirect::to("/account"))
}

pub async fn logout(auth: Auth<User>) -> laravel::Result<Redirect> {
    auth.logout().await?;

    Ok(Redirect::to("/"))
}
