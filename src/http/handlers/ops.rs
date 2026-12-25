use hmac::{Hmac, KeyInit, Mac};
use laravel::prelude::*;
use laravel::task;
use serde_json::{Map, json};
use sha2::Sha256;

use crate::config::production::Production;
use crate::observability::readiness::{self, Check};
use crate::observability::{metrics, ops};

/// `GET /ready`: `200` while the server can answer, naming what is degraded, and `503` naming
/// what fails. The body holds check names and outcomes only, and no one may keep it.
pub async fn ready() -> laravel::Result<Response> {
    let checks = readiness::check().await?;
    let named = |outcome: Check| -> Vec<&str> {
        checks
            .iter()
            .filter(|(_, checked)| *checked == outcome)
            .map(|(name, _)| *name)
            .collect()
    };
    let failing = named(Check::Failing);
    let status = match failing.is_empty() {
        true => StatusCode::OK,
        false => StatusCode::SERVICE_UNAVAILABLE,
    };
    let body = json!({
        "ready": failing.is_empty(),
        "checks": Map::from_iter(checks.map(|(name, outcome)| (name.to_owned(), json!(outcome)))),
        "degraded": named(Check::Degraded),
        "failing": failing,
    });
    Ok(Json(body).with_status(status).with_header("cache-control", "no-store"))
}

/// `GET /metrics`: Prometheus' text format, to the bearer of `METRICS_TOKEN`, else `401`; `404`
/// while it is unset. Without the database's answer within 2 seconds, the counters and
/// `context9_db_up 0`.
pub async fn metrics(request: Request) -> laravel::Result<Response> {
    let token = laravel::config().section::<Production>().metrics_token.clone();
    if token.is_empty() {
        return Err(laravel::abort(404));
    }
    if !same(request.bearer_token().unwrap_or_default(), &token) {
        return Ok(StatusCode::UNAUTHORIZED.with_header("www-authenticate", "Bearer"));
    }
    let snapshot = task::timeout(2.seconds(), ops::snapshot())
        .await
        .ok()
        .and_then(Result::ok);
    Ok(metrics::render(snapshot.as_ref())
        .with_header("content-type", "text/plain; version=0.0.4; charset=utf-8")
        .with_header("cache-control", "no-store"))
}

/// Whether `given` is `token`, in constant time: HMACs under the token, of equal length whatever
/// was sent, compared by `verify_slice`.
fn same(given: &str, token: &str) -> bool {
    let mac = |text: &str| {
        let mut mac = Hmac::<Sha256>::new_from_slice(token.as_bytes()).expect("HMAC takes a key of any length");
        mac.update(text.as_bytes());
        mac
    };
    mac(given).verify_slice(&mac(token).finalize().into_bytes()).is_ok()
}
