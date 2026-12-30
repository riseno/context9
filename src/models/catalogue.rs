use laravel::model::model;
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

/// A package a library ships as, which is how a registry's feed finds the library.
#[model]
pub struct LibraryPackage {
    pub id: u64,
    pub library_id: u64,
    pub registry: String,
    pub name: String,
    pub last_seen_version: Option<String>,
}

/// How far a feed was read.
#[model]
pub struct FeedCursor {
    #[key]
    pub feed: String,
    pub cursor: Option<String>,
    pub etag: Option<String>,
    /// Pulls that failed in a row.
    #[default]
    pub failures: i32,
    pub updated_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    Found,
    Queued,
    Skipped,
}

/// A repository discovery found, and what was decided about it.
#[model(table = "catalogue_candidates")]
pub struct Candidate {
    #[key]
    pub repo: String,
    pub registries: serde_json::Value,
    pub license: String,
    pub stars: i64,
    /// The lowest is queued first.
    pub sort_key: f64,
    pub status: CandidateStatus,
    pub reason: Option<String>,
    pub decided_at: Timestamp,
    pub retry_after: Option<Timestamp>,
}

/// One count of one day.
#[model(table = "catalogue_counters")]
pub struct Counter {
    pub day: Date,
    /// The table's key is `(day, name)`, which a model cannot say: filter on both to write one row,
    /// as `find`, `update` and `delete` by this key reach every day's.
    #[key]
    pub name: String,
    pub count: i64,
}
