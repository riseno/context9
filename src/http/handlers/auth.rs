use laravel::auth::Auth;
use laravel::auth::social::{self, Provider};
use laravel::http::middleware::Throttle;
use laravel::http::{Next, middleware};
use laravel::inertia::{self, Page, props};
use laravel::model::create;
use laravel::prelude::*;
use laravel::time::Timestamp;

use super::account;
use crate::http::middleware::client_network::hashed_client_network;
use crate::models::User;

/// 10 a minute per client network, as every other limit counts, so the /64s of one IPv6 /48
/// share them. A callback with a valid state costs a token exchange and a profile read at GitHub.
#[middleware]
pub async fn throttle_logins(request: Request, next: Next) -> laravel::Result<Response> {
    Throttle::per_minute(10)
        .bucket("auth")
        .by(format!("net:{}", hashed_client_network()))
        .handle(request, next)
        .await
}

/// `GET /login`, where `Authenticate` sends guests: what logging in keeps, and the way to GitHub.
#[laravel::auth::page(login)]
pub async fn login() -> Page {
    inertia::render("Login", props! {})
}

pub async fn redirect() -> laravel::Result<Redirect> {
    social::redirect(Provider::GITHUB)
}

/// Signs the GitHub user in, making their account on the first login and refreshing the login
/// (GitHub lets it change) on each, and returns them to the page that sent them to log in, if one
/// did. The token and the rest of the profile end here.
pub async fn callback(auth: Auth<User>) -> laravel::Result<Redirect> {
    let profile = match social::user(Provider::GITHUB).await {
        Ok(profile) => profile,
        Err(social::Error::Denied) => {
            inertia::flash("status", "GitHub login was cancelled.")?;
            return Ok(Redirect::to("/"));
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

    Ok(Redirect::intended(account::show, ()))
}

/// Also clears the browser's history, so the back button cannot bring back the account page and a
/// key it showed.
pub async fn logout(auth: Auth<User>) -> laravel::Result<Redirect> {
    auth.logout().await?;
    inertia::clear_history()?;

    Ok(Redirect::to("/"))
}
