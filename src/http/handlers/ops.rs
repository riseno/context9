use laravel::prelude::*;
use serde_json::{Map, json};

use crate::observability::readiness::{self, Check};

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
