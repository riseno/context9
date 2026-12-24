use laravel::auth::social::{self, Driver, Profile, Tokens};
use laravel::http::client;
use serde_json::{Value, json};

use crate::ingest::net::USER_AGENT;

/// GitHub login asking for no scopes (the built-in driver asks for the email addresses): `/user`
/// answers the public profile without one. The profile keeps the id and login, and of the rest
/// only the account's creation date.
pub struct GitHub;

impl Driver for GitHub {
    fn authorize_url(&self) -> String {
        "https://github.com/login/oauth/authorize".to_owned()
    }

    fn token_url(&self) -> String {
        "https://github.com/login/oauth/access_token".to_owned()
    }

    fn scopes(&self) -> &[&str] {
        &[]
    }

    async fn user(&self, tokens: &Tokens<'_>) -> Result<Profile, social::Error> {
        let user: Value = client::get("https://api.github.com/user")
            .token(tokens.access_token())
            .accept("application/vnd.github+json")
            .user_agent(USER_AGENT)
            .ensure_successful()
            .await
            .and_then(|response| response.json())
            .map_err(|error| social::Error::Provider(format!("couldn't fetch the GitHub profile: {error}")))?;

        Ok(Profile {
            id: user["id"].as_i64().map(|id| id.to_string()).unwrap_or_default(),
            nickname: user["login"].as_str().map(str::to_owned),
            raw: json!({ "created_at": user["created_at"] }),
            ..Profile::default()
        })
    }
}
