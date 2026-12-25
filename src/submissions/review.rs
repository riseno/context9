//! An operator's decisions: a submission approved (indexed as on-demand would index it, the star
//! floor waived) or rejected, and a library disallowed or taken down at its owner's request.

use laravel::db;
use laravel::errors::Status;
use laravel::model::{create, update};

use super::validate::{self, NOT_FOUND};
use crate::config::ondemand::OnDemand;
use crate::ingest::pipeline;
use crate::ingest::register::{self, RegisterError, Repo};
use crate::models::{
    FoundVia, Library, LibraryKind, LibraryOrigin, LibraryState, LibraryVersion, Submission, SubmissionState, Takedown,
    User, VersionState, takedown,
};
use crate::ondemand::request::{self, Lookup, NOT_ALLOWED};
use crate::workflows::IndexLibraryVersion;

/// Why approval refuses a repository whose library an operator or a check withdrew.
const DISALLOWED: &str = "the library is disallowed on this server, so nothing was queued";

/// Why an operator's action changed nothing, or (`Checks`) only rejected the submission.
#[derive(Debug, thiserror::Error, Status)]
pub enum Refused {
    #[error("There is no such submission.")]
    #[status(404)]
    NoSubmission,
    #[error("No library has this ID.")]
    #[status(404)]
    NoLibrary,
    #[error("The submission is not waiting for review.")]
    #[status(409)]
    Reviewed,
    /// The checks approval runs again refused the repository, so the submission is rejected.
    #[error("{0}")]
    #[status(422)]
    Checks(String),
    /// `LIBRARY_CAP` libraries are held, lookups' own aside, so a new one is not registered; the
    /// submission stays waiting.
    #[error("The server holds as many libraries as LIBRARY_CAP allows: raise it, or take one down, first.")]
    #[status(409)]
    Full,
    #[error("GitHub did not answer about the repository; try again in a minute.")]
    #[status(503)]
    Busy,
}

/// Registers the submission's repository as an on-demand library found by a search (no registry
/// vouched for it) and queues its first run on `ondemand`, once its checks pass again but the star
/// floor: a takedown, the operator's policy, and what GitHub says (private, archived, 5 GB, a
/// licence it names that is not OSI-approved). A licence GitHub names none for is the clone's to
/// show, as for every on-demand library, so the first run refuses a repository without one; a
/// repository off GitHub is asked nothing before its clone. A refusal rejects the submission with
/// its reason, or marks it `refused` when the reason is not the repository's own
/// ([`validate::lasting`]), so it can be submitted again. `reason` is kept on the submission, which
/// its submitter sees. Returns the library ID.
pub async fn approve(operator: &User, submission_id: u64, reason: &str) -> laravel::Result<String> {
    let mut submission = waiting(submission_id).await?;
    let repo = register::parse_repo(&submission.repo_url).map_err(|error| Refused::Checks(error.to_string()))?;
    let library = match refusal(&repo).await? {
        Some(refusal) => Err(refusal),
        None => registered(&repo).await?,
    };
    let subject = format!("submission {submission_id}");
    match library {
        // Registered before the submission reads as approved, which a library gone would close.
        Ok(library) => {
            review(
                &mut submission,
                operator,
                SubmissionState::Approved,
                reason,
                Some(library.id),
            )
            .await?;
            audit(operator, "approve", &subject, reason);
            Ok(submission.slug)
        }
        Err(refusal) => {
            let state = match validate::lasting(&refusal) {
                true => SubmissionState::Rejected,
                false => SubmissionState::Refused,
            };
            review(&mut submission, operator, state, &refusal, None).await?;
            audit(operator, "approve_refused", &subject, reason);
            Err(Refused::Checks(refusal).into())
        }
    }
}

/// Why approval refuses the repository: a takedown, the operator's policy, or GitHub's view of it,
/// the star floor aside. A GitHub that did not answer is [`Refused::Busy`].
async fn refusal(repo: &Repo) -> laravel::Result<Option<String>> {
    if Takedown::covers(&repo.slug, &repo.url).await? {
        return Ok(Some(takedown::REASON.to_owned()));
    }
    if !validate::allowed(repo, &OnDemand::current()) {
        return Ok(Some(NOT_ALLOWED.to_owned()));
    }
    match request::precheck(&repo.url, &repo.slug, 0).await {
        None => Ok(None),
        Some(Lookup::Rejected { reason, .. }) => Ok(Some(reason)),
        Some(Lookup::Unknown) => Ok(Some(NOT_FOUND.to_owned())),
        Some(_) => Err(Refused::Busy.into()),
    }
}

/// The repository as an on-demand library found by a search, its first run queued on `ondemand`,
/// or why it cannot be registered.
async fn registered(repo: &Repo) -> laravel::Result<Result<Library, String>> {
    if request::no_room_for_an_approval().await? && Library::first_where(Library::slug.eq(&repo.slug)).await?.is_none()
    {
        return Err(Refused::Full.into());
    }
    match register::register_on_demand(LibraryKind::Git, &repo.url, FoundVia::Search).await {
        Ok(registered) => {
            IndexLibraryVersion::new(registered.version.id)
                .start_once(LibraryOrigin::OnDemand)
                .await?;
            Ok(Ok(registered.library))
        }
        // Added meanwhile, by a lookup or an operator: the submission follows that library, unless
        // it is disallowed, when nothing would index it.
        Err(RegisterError::Exists(slug)) => {
            let library = Library::query().filter(Library::slug.eq(&slug)).first_or_fail().await?;
            Ok(match library.state {
                LibraryState::Disallowed => Err(DISALLOWED.to_owned()),
                _ => Ok(library),
            })
        }
        Err(RegisterError::Invalid(refusal)) => Ok(Err(refusal)),
        Err(RegisterError::Other(error)) => Err(error),
    }
}

/// Rejects the submission with `reason`, which its submitter sees and which answers the
/// repository's submissions for 30 days. Returns the library ID it would have had.
pub async fn reject(operator: &User, submission_id: u64, reason: &str) -> laravel::Result<String> {
    let mut submission = waiting(submission_id).await?;
    review(&mut submission, operator, SubmissionState::Rejected, reason, None).await?;
    audit(operator, "reject", &format!("submission {submission_id}"), reason);
    Ok(submission.slug)
}

/// Ends serving the library at once and answers its lookups with `reason`; every run of it fails
/// with `reason` until `library:remove`. Returns the library ID.
pub async fn disallow(operator: &User, slug: &str, reason: &str) -> laravel::Result<String> {
    let library = db::transaction(async |_| withdraw(slug, reason).await).await?;
    audit(operator, "disallow", &library.slug, reason);
    Ok(library.slug)
}

/// Withdraws the library, answering [`takedown::REASON`], and records the takedown by its ID and
/// its repository URL, so no run, lookup, submission or approval indexes either again. Nothing
/// else is cleared. Returns the library ID.
pub async fn takedown(operator: &User, slug: &str, reason: &str, requested_by: &str) -> laravel::Result<String> {
    let slug = db::transaction(async |_| {
        let library = withdraw(slug, takedown::REASON).await?;
        create!(Takedown {
            slug: &library.slug,
            repo_url: library.repo_url.to_lowercase(),
            reason,
            requested_by,
            operator_id: operator.id,
        })
        .await?;
        Ok(library.slug)
    })
    .await?;
    audit(operator, "takedown", &slug, reason);
    Ok(slug)
}

async fn waiting(submission_id: u64) -> laravel::Result<Submission> {
    let submission = Submission::find(submission_id).await?.ok_or(Refused::NoSubmission)?;
    match submission.state {
        SubmissionState::PendingReview => Ok(submission),
        _ => Err(Refused::Reviewed.into()),
    }
}

async fn review(
    submission: &mut Submission,
    operator: &User,
    state: SubmissionState,
    reason: &str,
    library_id: Option<u64>,
) -> laravel::Result<()> {
    update!(submission {
        state,
        reason: Some(reason.to_owned()),
        library_id,
        reviewed_by: Some(operator.id),
        reviewed_at: laravel::now(),
    })
    .await
}

/// Deletes the library's documents and marks it disallowed and every version failed with `reason`,
/// which its status answers. The owner's `disallow` is dropped from the config, so the library is
/// [`withdrawn`](pipeline::withdrawn) and no run indexes it, whatever the owner's config says next.
async fn withdraw(slug: &str, reason: &str) -> laravel::Result<Library> {
    // Deleting a large library's snippets, or waiting on a run that holds its row, may outlast the
    // web server's statement timeout.
    db::query!("SET LOCAL statement_timeout = 0").statement().await?;
    // Locked first, as `pipeline::finalize` locks it.
    let mut library = Library::query()
        .filter(Library::slug.eq(slug))
        .lock_for_update()
        .first()
        .await?
        .ok_or(Refused::NoLibrary)?;
    let mut config = library.config.clone();
    if let Some(serde_json::Value::Object(config)) = &mut config {
        config.remove("disallow");
    }
    pipeline::withdraw(&mut library, config).await?;
    update!(LibraryVersion::query().filter(LibraryVersion::library_id.eq(library.id)) {
        state: VersionState::Error,
        error: reason,
    })
    .await?;
    Ok(library)
}

/// The `audit` line of an operator's action: who, what, on which submission or library, and how
/// long the reason was. No reason, report or submitter text is logged.
fn audit(operator: &User, action: &str, subject: &str, reason: &str) {
    tracing::info!(
        target: "audit",
        operator = %operator.login,
        action,
        subject,
        reason_chars = reason.chars().count(),
        "operator action"
    );
}
