//! A submission's checks, which are on-demand's own: the operator's policy, then for a repository
//! a registry names on-demand's [`request::admit`] and [`request::add`], and for any other (or one
//! short of the star floor only) its [`request::checked`] without the floor.

use crate::config::ondemand::OnDemand;
use crate::ingest::host::{Host, RepoMeta};
use crate::ingest::register::Repo;
use crate::models::LibraryKind;
use crate::ondemand::request::{self, Lookup, NOT_ALLOWED};
use crate::ondemand::{policy, source};
use crate::submissions::Submitted;

pub(super) const NOT_FOUND: &str = "the repository does not exist or is not public";

/// The repository queued as on-demand would queue it, waiting for review (with what GitHub said
/// of it), or refused. Only a GitHub repository is queued unreviewed, as the star floor is read
/// from GitHub's API, and none while on-demand is off; a repository elsewhere waits for review
/// unchecked.
pub(super) async fn validate(repo: &Repo) -> laravel::Result<(Submitted, Option<RepoMeta>)> {
    let config = OnDemand::current();
    if !allowed(repo, &config) {
        return Ok((rejected(NOT_ALLOWED), None));
    }
    let named = match config.enabled && Host::from_url(&repo.url) == Host::GitHub {
        true => source::registry_names_repo(&repo.url).await,
        false => None,
    };
    // `Ok` passed the checks and waits for the operator, as `checked` answers.
    let checked = match named {
        Some(found_via) => match request::admit(&config).await? {
            Some(stopped) => Err(stopped),
            None => {
                let min_stars = policy::min_stars(&repo.url, &config);
                match request::add(LibraryKind::Git, &repo.url, min_stars, found_via, &config).await? {
                    // Approval waives the star floor, so one refused for nothing else waits for it.
                    Lookup::Rejected { .. } => request::checked(&repo.url, &repo.slug, 0).await,
                    lookup => Err(lookup),
                }
            }
        },
        None => request::checked(&repo.url, &repo.slug, 0).await,
    };
    let lookup = match checked {
        Ok(github) => {
            let slug = repo.slug.clone();
            return Ok((Submitted::PendingReview { slug }, github));
        }
        Err(lookup) => lookup,
    };
    let submitted = match lookup {
        Lookup::Pending { slug, .. } => Submitted::Queued { slug },
        Lookup::Ready(slug) | Lookup::Failed { slug, .. } => Submitted::Existing { slug },
        Lookup::Rejected { reason, .. } => rejected(&reason),
        Lookup::Unknown => rejected(NOT_FOUND),
        Lookup::Throttled { retry_after_seconds } => Submitted::Throttled { retry_after_seconds },
        Lookup::Busy | Lookup::Disabled => Submitted::Busy,
    };
    Ok((submitted, None))
}

/// Whether the operator's policy lets the repository in: `ONDEMAND_HOSTS`, `ONDEMAND_DENY` and
/// `ONDEMAND_ALLOW`.
pub(super) fn allowed(repo: &Repo, config: &OnDemand) -> bool {
    policy::slug_allowed(&repo.slug, config) && policy::host_allowed(&repo.url, config)
}

/// Whether a refusal is the repository's own (its licence, size, visibility, state) and so kept
/// for 30 days, not one of the server's settings or a repository GitHub may show later.
pub(super) fn lasting(reason: &str) -> bool {
    ![NOT_ALLOWED, NOT_FOUND].contains(&reason)
}

fn rejected(reason: &str) -> Submitted {
    Submitted::Rejected {
        reason: reason.to_owned(),
    }
}
