use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::ApiError;
use crate::config::ingest::Ingest;
use crate::ingest::host::Host;
use crate::ingest::net;
use crate::ingest::register::{self, RegisterError};
use crate::models::LibraryKind;
use crate::workflows::IndexLibraryVersion;

#[laravel::input]
pub struct AddRepo {
    url: String,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
}

/// `POST /api/v2/add/repo/{provider}`: adds a git repository and queues its indexing. Operator-only
/// (`INGEST_ADMIN_TOKEN`) until public submissions open. Errors never repeat the request.
pub async fn store(Params(provider): Params<String>, request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let token = Ingest::current().admin_token;
    if token.is_empty() {
        return Err(ApiError::Disabled.into());
    }
    // Digests of equal length, so the comparison says nothing about the token's length.
    let given = request.bearer_token().unwrap_or_default();
    if Sha256::digest(given) != Sha256::digest(&token) {
        return Err(ApiError::Unauthorized.into());
    }
    let invalid = |message| laravel::Error::from(ApiError::InvalidRequest(message));
    let host = match provider.as_str() {
        "github" => Some(Host::GitHub),
        "gitlab" => Some(Host::GitLab),
        "bitbucket" => Some(Host::Bitbucket),
        "git" => None,
        _ => return Err(invalid("provider must be github, gitlab, bitbucket or git")),
    };
    let body: AddRepo = request
        .json()
        .map_err(|_| invalid("the body must be JSON with a `url` string"))?;
    if !body.url.starts_with("https://") {
        return Err(invalid("url must be a public https:// URL"));
    }
    // Everything below reads the URL built from this one parse, as git will.
    let repo = register::parse_repo(&body.url).map_err(|_| invalid("url must look like https://host/owner/name"))?;
    if net::check_url(&repo.url).await.is_err() {
        return Err(invalid("url must be a public https:// URL"));
    }
    if host.is_some_and(|host| Host::from_url(&repo.url) != host) {
        return Err(invalid("url is not on the provider's host"));
    }
    if body.git_ref.as_deref().is_some_and(|name| !is_ref_name(name)) {
        return Err(invalid("ref must be a branch or tag name"));
    }
    let slug = repo.slug;

    let registered = match register::register(LibraryKind::Git, &repo.url, body.git_ref.as_deref(), None).await {
        Ok(registered) => registered,
        Err(RegisterError::Exists(_)) => return Err(ApiError::Conflict(format!("{slug} is already added")).into()),
        // The URL parsed above, so the slug belongs to another repository.
        Err(RegisterError::Invalid(_)) => {
            return Err(ApiError::Conflict(format!("{slug} is taken by another repository")).into());
        }
        Err(RegisterError::Other(error)) => return Err(error),
    };
    let version_id = registered.version.id;
    IndexLibraryVersion {
        library_version_id: version_id,
    }
    .start()
    .unique(format!("index.{version_id}"))
    .await?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "id": slug, "state": "queued" }))))
}

/// Letters, digits and `._/-`, at most 200, not starting with `-` or `/`.
fn is_ref_name(name: &str) -> bool {
    name.len() <= 200
        && !name.starts_with(['-', '/'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && !name.is_empty()
}
