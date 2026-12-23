use hmac::{Hmac, KeyInit, Mac};
use laravel::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;

use super::ApiError;
use crate::config::ingest::Ingest;
use crate::ingest::refresh::{self, RunSummary};
use crate::ingest::register;
use crate::models::{Library, LibraryVersion};

/// GitHub's deliveries stay well under this; a larger body gets a `413` before it is hashed.
pub const MAX_BODY_BYTES: usize = 256 * 1024;

#[derive(Deserialize)]
struct Push {
    repository: Repository,
}

#[derive(Deserialize)]
struct Repository {
    html_url: String,
}

/// `POST /api/v2/webhooks/github`: a `push` checks the stored library's versions as the scheduled
/// refresh would. The payload's SHA and ref are never trusted; only its repository URL names the
/// library. Nothing is read before the signature verifies.
pub async fn github(request: Request) -> laravel::Result<(StatusCode, Json<Value>)> {
    let secret = Ingest::current().webhook_secret;
    if secret.is_empty() {
        return Err(ApiError::Disabled.into());
    }
    let body = request.content().map(|body| body.as_ref()).unwrap_or_default();
    if !verify(&secret, body, request.header("x-hub-signature-256")) {
        return Err(ApiError::BadSignature.into());
    }
    match request.header("x-github-event") {
        Some("ping") => Ok((StatusCode::OK, Json(json!({ "ok": true })))),
        Some("push") => {
            let summary = push(body).await?;
            Ok((StatusCode::ACCEPTED, Json(serde_json::to_value(summary)?)))
        }
        _ => Ok((StatusCode::ACCEPTED, Json(json!({ "ignored": true })))),
    }
}

/// Whether `header` is `sha256=<hex>` of the HMAC-SHA256 of `body` under `secret`, compared in
/// constant time.
pub fn verify(secret: &str, body: &[u8], header: Option<&str>) -> bool {
    let Some(signature) = header
        .and_then(|header| header.strip_prefix("sha256="))
        .and_then(|hex| hex::decode(hex).ok())
    else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    mac.verify_slice(&signature).is_ok()
}

async fn push(body: &[u8]) -> laravel::Result<RunSummary> {
    let invalid = || ApiError::InvalidRequest("a push payload names its repository's `html_url`");
    let push: Push = serde_json::from_slice(body).map_err(|_| invalid())?;
    let repo = register::parse_repo(&push.repository.html_url).map_err(|_| invalid())?;
    let mut summary = RunSummary::default();
    let Some(library) = Library::first_where(Library::slug.eq(repo.slug)).await? else {
        return Ok(summary);
    };
    let versions = LibraryVersion::query()
        .filter(LibraryVersion::library_id.eq(library.id))
        .get()
        .await?;
    for version in &versions {
        summary.add(refresh::check(version, &library, false).await?);
    }
    Ok(summary)
}
