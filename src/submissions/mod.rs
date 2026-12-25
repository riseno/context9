//! A repository a signed-in user asks to have indexed, checked as an on-demand lookup is: one a
//! registry names is queued as a lookup would queue it, and any other waits for an operator.

pub mod review;
mod validate;

use laravel::db;
use laravel::model::{create, update};
use laravel::rate_limit::{self, Limit};
use laravel::time::{Dates, ToSpan};

use crate::config::limits::Limits;
use crate::ingest::host::RepoMeta;
use crate::ingest::register::{self, Repo};
use crate::models::{Library, Submission, SubmissionState, Takedown, User, takedown};
use crate::ondemand::registry::clean_repo_url;
use crate::ondemand::status::{self, Status};

/// Submissions waiting for an operator; past it, a submission is answered as busy.
pub const MAX_PENDING_REVIEW: u64 = 200;
const NOT_A_REPO: &str = "it is not a repository URL, such as https://github.com/owner/name";
pub(crate) const TOO_YOUNG: &str = "the GitHub account is not 30 days old yet";
const REMOVED: &str = "the library was removed";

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

/// Submits `repo_url` for `user`, whose GitHub account must be 30 days old, as for a key. A library
/// already there, an open submission of the repository, its rejection in the last 30 days, or a
/// takedown answers at once and costs nothing; anything else spends one of the GitHub account's
/// `LIMIT_SUBMISSIONS_PER_DAY` (so signing in anew lifts nothing), whatever the checks answer.
pub async fn submit(user: &User, repo_url: &str) -> laravel::Result<Submitted> {
    if !user.old_enough_for_keys() {
        return Ok(Submitted::Rejected {
            reason: TOO_YOUNG.to_owned(),
        });
    }
    let Some(repo) = clean_repo_url(repo_url.trim()).and_then(|url| register::parse_repo(&url).ok()) else {
        return Ok(Submitted::Rejected {
            reason: NOT_A_REPO.to_owned(),
        });
    };
    // Here, not left to the checks: `validate` answers a refusal of `request::add` with the
    // floor-free precheck's answer, which knows no takedown.
    if Takedown::covers(&repo.slug, &repo.url).await? {
        return Ok(Submitted::Rejected {
            reason: takedown::REASON.to_owned(),
        });
    }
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
    let (key, per_day) = daily_quota(user);
    if let Err(limited) = rate_limit::attempt(&key, per_day).await? {
        return Ok(Submitted::Throttled {
            retry_after_seconds: limited.retry_after().as_secs().max(1),
        });
    }
    let (submitted, github) = validate::validate(&repo).await?;
    record(user, &repo, submitted, github).await
}

/// How many of the day's submissions the user's GitHub account has left.
pub async fn remaining_today(user: &User) -> laravel::Result<u32> {
    let (key, per_day) = daily_quota(user);
    Ok(rate_limit::check(&key, per_day)
        .await?
        .map_or(0, |quota| quota.remaining()))
}

fn daily_quota(user: &User) -> (String, Limit) {
    (
        format!("submissions:github:{}", user.github_id),
        Limit::per_day(Limits::current().submissions_per_day.max(1)),
    )
}

/// What a submission of the library ID is answered without a check: the library there (refused,
/// if it was), the open submission, or a rejection of the last 30 days, counted from the
/// operator's review when there was one. A queued or approved submission whose library is gone is
/// closed as failed, and the repository is checked again.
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
    let Some(mut latest) = latest else {
        return Ok(None);
    };
    Ok(match latest.state {
        SubmissionState::Queued | SubmissionState::Approved => {
            update!(latest {
                state: SubmissionState::Failed,
                reason: Some(REMOVED.to_owned()),
            })
            .await?;
            None
        }
        SubmissionState::PendingReview => Some(Submitted::PendingReview { slug }),
        SubmissionState::Rejected => {
            let rejected_at = latest.reviewed_at.unwrap_or(latest.created_at);
            (!rejected_at.plus(30.days()).is_past()).then(|| Submitted::Rejected {
                reason: latest.reason.unwrap_or_default(),
            })
        }
        SubmissionState::Indexed | SubmissionState::Failed | SubmissionState::Refused => None,
    })
}

/// The user's newest submissions, a queued or approved one in the state its library is in now:
/// indexed once served, failed (with why) when its first run failed or it was removed, rejected
/// when it was withdrawn. The pipeline never writes to submissions.
pub async fn listed(user: &User, limit: u64) -> laravel::Result<Vec<Submission>> {
    let mut submissions = Submission::query()
        .filter(Submission::user_id.eq(user.id))
        .order_by(Submission::id.desc())
        .limit(limit)
        .get()
        .await?;
    for submission in &mut submissions {
        if !matches!(submission.state, SubmissionState::Queued | SubmissionState::Approved) {
            continue;
        }
        (submission.state, submission.reason) = match status::status_of(&submission.slug).await? {
            Some(Status::Pending { .. }) => continue,
            Some(Status::Ready) => (SubmissionState::Indexed, None),
            Some(Status::Failed { reason, .. }) => (SubmissionState::Failed, Some(reason)),
            Some(Status::RetryDue) => (SubmissionState::Failed, None),
            Some(Status::Rejected { reason }) => (SubmissionState::Rejected, Some(reason)),
            None => (SubmissionState::Failed, Some(REMOVED.to_owned())),
        };
    }
    Ok(submissions)
}

/// Keeps a submission that was queued, waits for review (with what GitHub said of it) or was
/// refused for what the repository is ([`validate::lasting`]), and answers it; another submission
/// of the repository opened meanwhile answers as that one.
async fn record(
    user: &User,
    repo: &Repo,
    submitted: Submitted,
    github: Option<RepoMeta>,
) -> laravel::Result<Submitted> {
    let (state, reason, library_id) = match &submitted {
        Submitted::Queued { slug } => {
            let library = Library::first_where(Library::slug.eq(slug)).await?;
            (SubmissionState::Queued, None, library.map(|library| library.id))
        }
        Submitted::PendingReview { .. } => (SubmissionState::PendingReview, None, None),
        Submitted::Rejected { reason } if validate::lasting(reason) => {
            (SubmissionState::Rejected, Some(reason.clone()), None)
        }
        _ => return Ok(submitted),
    };
    let github = github.unwrap_or_default();
    let created = create!(Submission {
        user_id: user.id,
        repo_url: &repo.url,
        slug: &repo.slug,
        state,
        reason,
        stars: github.stars,
        license: github.license,
        library_id,
    })
    .await;
    match created {
        Ok(_) => Ok(submitted),
        Err(error) if db::is_unique_violation(&error) => Ok(answered(&repo.slug).await?.unwrap_or(submitted)),
        Err(error) => Err(error),
    }
}
