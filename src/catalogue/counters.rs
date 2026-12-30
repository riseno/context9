//! Each day's counts of the calls and runs made to keep the catalogue current.

use std::collections::BTreeMap;

use laravel::db;
use laravel::time::civil::Date;

use crate::models::Counter as CounterRow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counter {
    RemoteCheck,
    GithubApi,
    GithubGraphql,
    RefreshRun,
    FeedEvent,
    FeedPull,
    FeedFailure,
}

impl Counter {
    pub const ALL: [Counter; 7] = [
        Counter::RemoteCheck,
        Counter::GithubApi,
        Counter::GithubGraphql,
        Counter::RefreshRun,
        Counter::FeedEvent,
        Counter::FeedPull,
        Counter::FeedFailure,
    ];

    /// The name the count is stored and reported under.
    pub fn name(self) -> &'static str {
        match self {
            Counter::RemoteCheck => "remote_check",
            Counter::GithubApi => "github_api",
            Counter::GithubGraphql => "github_graphql",
            Counter::RefreshRun => "refresh_run",
            Counter::FeedEvent => "feed_event",
            Counter::FeedPull => "feed_pull",
            Counter::FeedFailure => "feed_failure",
        }
    }
}

/// Adds `by` to today's count; a failure is reported, so a count never fails what it counts.
pub async fn count(name: Counter, by: u64) {
    let (day, name, by) = (
        laravel::time::today(),
        name.name(),
        i64::try_from(by).unwrap_or(i64::MAX),
    );
    let counted = db::query!(
        "INSERT INTO catalogue_counters (day, name, count) VALUES ({day}, {name}, {by})
         ON CONFLICT (day, name) DO UPDATE SET count = catalogue_counters.count + excluded.count"
    )
    .insert()
    .await;
    if let Err(error) = counted {
        laravel::report(error);
    }
}

/// The counts of `day` by name; a name that counted nothing is absent.
pub async fn day(day: Date) -> laravel::Result<BTreeMap<String, u64>> {
    let rows = CounterRow::query().filter(CounterRow::day.eq(day)).get().await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.name, u64::try_from(row.count).unwrap_or(0)))
        .collect())
}
