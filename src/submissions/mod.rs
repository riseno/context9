//! A repository a signed-in user asks to have indexed, checked as an on-demand lookup is: one a
//! registry names is queued as a lookup would queue it, and any other waits for an operator.

mod validate;

use laravel::db;
use laravel::model::create;
use laravel::rate_limit::{self, Limit};
use laravel::time::{Dates, ToSpan};

use crate::config::limits::Limits;
use crate::ingest::register::{self, Repo};
use crate::models::{Library, Submission, SubmissionState, User};
use crate::ondemand::registry::clean_repo_url;
use crate::ondemand::status::{self, Status};

/// Submissions waiting for an operator; past it, a submission is answered as busy.
const MAX_PENDING_REVIEW: u64 = 200;
const NOT_A_REPO: &str = "it is not a repository URL, such as https://github.com/owner/name";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted {
    Queued {
        slug: String,
    },
    PendingReview {
        slug: String,
    },
    /// A library has the ID already.
    Existing {
        slug: String,
    },
    Rejected {
        reason: String,
    },
    Throttled {
        retry_after_seconds: u64,
    },
    /// The operator's queue or on-demand's is full, or GitHub did not answer; nothing is kept.
    Busy,
}

/// Submits `repo_url` for `user`. A library already there, an open submission of the repository,
/// or its rejection in the last 30 days answers at once and costs nothing; anything else spends
/// one of the user's `LIMIT_SUBMISSIONS_PER_DAY`, whatever the checks then answer.
pub async fn submit(user: &User, repo_url: &str) -> laravel::Result<Submitted> {
    let Some(repo) = clean_repo_url(repo_url.trim()).and_then(|url| register::parse_repo(&url).ok()) else {
        return Ok(Submitted::Rejected {
            reason: NOT_A_REPO.to_owned(),
        });
    };
    if let Some(answer) = answered(&repo.slug).await? {
        return Ok(answer);
    }
    let pending = Submission::query()
        .filter(Submission::state.eq(SubmissionState::PendingReview))
        .count()
        .await?;
    if pending >= MAX_PENDING_REVIEW {
        return Ok(Submitted::Busy);
    }
    let per_day = Limit::per_day(Limits::current().submissions_per_day.max(1));
    if let Err(limited) = rate_limit::attempt(&format!("submissions:{}", user.id), per_day).await? {
        return Ok(Submitted::Throttled {
            retry_after_seconds: limited.retry_after().as_secs().max(1),
        });
    }
    let submitted = validate::validate(&repo).await?;
    record(user, &repo, submitted).await
}

/// What a submission of the library ID is answered without a check: the library there (refused,
/// if it was), the open submission, or a rejection of the last 30 days, counted from the
/// operator's review when there was one.
async fn answered(slug: &str) -> laravel::Result<Option<Submitted>> {
    if let Some(status) = status::status_of(slug).await? {
        return Ok(Some(match status {
            Status::Rejected { reason } => Submitted::Rejected { reason },
            _ => Submitted::Existing { slug: slug.to_owned() },
        }));
    }
    let latest = Submission::query()
        .filter(Submission::slug.eq(slug))
        .order_by(Submission::id.desc())
        .first()
        .await?;
    let slug = slug.to_owned();
    Ok(latest.and_then(|latest| match latest.state {
        SubmissionState::Queued | SubmissionState::Approved => Some(Submitted::Queued { slug }),
        SubmissionState::PendingReview => Some(Submitted::PendingReview { slug }),
        SubmissionState::Rejected => {
            let rejected_at = latest.reviewed_at.unwrap_or(latest.created_at);
            (!rejected_at.plus(30.days()).is_past()).then(|| Submitted::Rejected {
                reason: latest.reason.unwrap_or_default(),
            })
        }
        SubmissionState::Indexed | SubmissionState::Failed => None,
    }))
}

/// Keeps a submission that was queued, waits for review or was rejected, and answers it; another
/// submission of the repository opened meanwhile answers as that one.
async fn record(user: &User, repo: &Repo, submitted: Submitted) -> laravel::Result<Submitted> {
    let (state, reason, library_id) = match &submitted {
        Submitted::Queued { slug } => {
            let library = Library::first_where(Library::slug.eq(slug)).await?;
            (SubmissionState::Queued, None, library.map(|library| library.id))
        }
        Submitted::PendingReview { .. } => (SubmissionState::PendingReview, None, None),
        Submitted::Rejected { reason } => (SubmissionState::Rejected, Some(reason.clone()), None),
        _ => return Ok(submitted),
    };
    let created = create!(Submission {
        user_id: user.id,
        repo_url: &repo.url,
        slug: &repo.slug,
        state,
        reason,
        library_id,
    })
    .await;
    match created {
        Ok(_) => Ok(submitted),
        Err(error) if db::is_unique_violation(&error) => Ok(answered(&repo.slug).await?.unwrap_or(submitted)),
        Err(error) => Err(error),
    }
}
