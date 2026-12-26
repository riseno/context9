//! `funding/ledger.json`, built into the binary: the operator's monthly edit is a commit and a deploy.

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ledger {
    /// The month the figures are for, `YYYY-MM`.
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

fn cents(usd: f64) -> i64 {
    (usd * 100.0).round() as i64
}

fn dollars(cents: i64) -> f64 {
    cents as f64 / 100.0
}
