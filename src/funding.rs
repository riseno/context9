//! `funding/ledger.json`, built into the binary: the operator's monthly edit is a commit and a deploy.

use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ledger {
    /// The month the figures are for, `YYYY-MM`.
    #[serde(deserialize_with = "month")]
    pub updated: String,
    pub monthly_cost: Vec<CostLine>,
    pub received_monthly_usd: f64,
    pub library_cap: u64,
    pub cap_options: Vec<CapOption>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostLine {
    pub item: String,
    pub usd: f64,
    pub basis: String,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapOption {
    pub library_cap: u64,
    pub monthly_usd: f64,
    pub note: String,
}

impl Ledger {
    pub fn load() -> serde_json::Result<Self> {
        serde_json::from_str(include_str!("../funding/ledger.json"))
    }

    /// The month's cost in dollars, added in whole cents.
    pub fn total(&self) -> f64 {
        dollars(self.monthly_cost.iter().map(|line| cents(line.usd)).sum())
    }
}

/// What `received` leaves of `total` to cover, never below zero.
pub fn gap(total: f64, received: f64) -> f64 {
    dollars((cents(total) - cents(received)).max(0))
}

/// The page formats this as a date, so a value it can't read must fail here instead.
fn month<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = String::deserialize(deserializer)?;
    let digits = |part: &str, len| part.len() == len && part.bytes().all(|byte| byte.is_ascii_digit());
    match value.split_once('-') {
        Some((year, month)) if digits(year, 4) && digits(month, 2) && ("01"..="12").contains(&month) => Ok(value),
        _ => Err(D::Error::custom(format!("`{value}` is not a `YYYY-MM` month"))),
    }
}

fn cents(usd: f64) -> i64 {
    (usd * 100.0).round() as i64
}

fn dollars(cents: i64) -> f64 {
    cents as f64 / 100.0
}
