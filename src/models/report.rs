use context9_core::LibraryId;
use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::config::limits::Limits;
use crate::models::{Library, User};
use crate::safety;
use crate::submissions::TOO_YOUNG;

/// Reports everyone together may send a day, so no number of accounts buries the operator's queue.
const GLOBAL_PER_DAY: u32 = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum ReportReason {
    Abuse,
    Licence,
    Private,
    Injection,
    Other,
}

/// A signed-in user's report about a library, for the operator.
#[model]
pub struct Report {
    pub id: u64,
    /// The reporter; `None` once their account is deleted.
    pub user_id: Option<u64>,
    /// `None` once the library is removed; `slug` stays.
    pub library_id: Option<u64>,
    pub slug: String,
    pub reason: ReportReason,
    /// As [`safety::screen`] leaves it.
    pub text: Option<String>,
    pub created_at: Timestamp,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reported {
    Received {
        slug: String,
    },
    /// No library has the ID.
    NotFound,
    Rejected {
        reason: String,
    },
    Throttled {
        retry_after_seconds: u64,
    },
}

/// Keeps `user`'s report about the library `slug`, its text screened, once their GitHub account
/// is 30 days old, as for a key, within the account's `LIMIT_REPORTS_PER_DAY` (so signing in anew
/// lifts nothing) and everyone's 500 a day.
pub async fn file(user: &User, slug: &str, reason: ReportReason, text: Option<&str>) -> laravel::Result<Reported> {
    if !user.old_enough_for_keys() {
        return Ok(Reported::Rejected {
            reason: TOO_YOUNG.to_owned(),
        });
    }
    let Ok(id) = slug.trim().parse::<LibraryId>() else {
        return Ok(Reported::NotFound);
    };
    let Some(library) = Library::first_where(Library::slug.eq(id.slug())).await? else {
        return Ok(Reported::NotFound);
    };
    let per_day = Limits::current().reports_per_day.max(1);
    // The account's first, so one past its own limit spends nobody else's.
    for (key, limit) in [
        (format!("reports:github:{}", user.github_id), per_day),
        ("reports:global".to_owned(), GLOBAL_PER_DAY),
    ] {
        if let Err(limited) = rate_limit::attempt(&key, Limit::per_day(limit)).await? {
            return Ok(Reported::Throttled {
                retry_after_seconds: limited.retry_after().as_secs().max(1),
            });
        }
    }
    create!(Report {
        user_id: user.id,
        library_id: library.id,
        slug: &library.slug,
        reason,
        text: text.map(|text| safety::screen(text).text),
    })
    .await?;
    Ok(Reported::Received { slug: library.slug })
}

/// The newest reports first.
pub async fn recent(limit: u64) -> laravel::Result<Vec<Report>> {
    Report::query().order_by(Report::id.desc()).limit(limit).get().await
}
