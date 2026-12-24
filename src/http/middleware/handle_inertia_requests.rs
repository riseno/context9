use laravel::inertia::{self, Props, props};
use laravel::prelude::*;
use serde_json::json;

use crate::models::User;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    /// The signed-in user's login and whether they operate the site, and nothing else of theirs. A
    /// notice for the next page (`status`) and a new key (`newKey`) go in its flash instead.
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;

        Ok(props! {
            auth => user.map(|user| json!({ "login": user.login, "operator": user.is_operator() })),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
