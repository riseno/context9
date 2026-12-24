//! A submission's checks, which are on-demand's own: the operator's policy, then on-demand's
//! [`request::add`] for a repository a registry names, or its [`request::precheck`] without the
//! star floor for any other.

use crate::config::ondemand::OnDemand;
use crate::ingest::host::Host;
use crate::ingest::register::Repo;
use crate::models::LibraryKind;
use crate::ondemand::request::{self, Lookup, NOT_ALLOWED};
use crate::ondemand::{policy, source};
use crate::submissions::Submitted;

const NOT_FOUND: &str = "the repository does not exist or is not public";

/// The repository queued as on-demand would queue it, waiting for review, or refused. Only a
/// GitHub repository is queued unreviewed, as the star floor is read from GitHub's API, and none
/// while on-demand is off.
pub(super) async fn validate(repo: &Repo) -> laravel::Result<Submitted> {
    let config = OnDemand::current();
    if !policy::slug_allowed(&repo.slug, &config) || !policy::host_allowed(&repo.url, &config) {
        return Ok(rejected(NOT_ALLOWED));
    }
    let named = match config.enabled && Host::from_url(&repo.url) == Host::GitHub {
        true => source::registry_names_repo(&repo.url).await,
        false => None,
    };
    let lookup = match named {
        Some(found_via) => {
            let min_stars = policy::min_stars(&repo.url, &config);
            request::add(LibraryKind::Git, &repo.url, min_stars, found_via, &config).await?
        }
        None => match request::precheck(&repo.url, &repo.slug, 0).await {
            None => {
                return Ok(Submitted::PendingReview {
                    slug: repo.slug.clone(),
                });
            }
            Some(refused) => refused,
        },
    };
    Ok(match lookup {
        Lookup::Pending { slug, .. } => Submitted::Queued { slug },
        Lookup::Ready(slug) | Lookup::Failed { slug, .. } => Submitted::Existing { slug },
        Lookup::Rejected { reason, .. } => rejected(&reason),
        Lookup::Unknown => rejected(NOT_FOUND),
        Lookup::Busy | Lookup::Throttled { .. } | Lookup::Disabled => Submitted::Busy,
    })
}

fn rejected(reason: &str) -> Submitted {
    Submitted::Rejected {
        reason: reason.to_owned(),
    }
}
