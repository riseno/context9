//! The operator's limits on what may be indexed on demand.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use laravel::http::client::reqwest::Url;
use sha2::{Digest, Sha256};

use crate::config::ondemand::OnDemand;
use crate::ingest::host::Host;

/// Whether the clone URL's host is one of `ONDEMAND_HOSTS`, exactly, one `www.` aside, on the
/// default port.
pub fn host_allowed(clone_url: &str, config: &OnDemand) -> bool {
    let bare = |host: &str| {
        let host = host.to_ascii_lowercase();
        host.strip_prefix("www.").map(str::to_owned).unwrap_or(host)
    };
    let url = Url::parse(clone_url).ok().filter(|url| url.port().is_none());
    let Some(host) = url.as_ref().and_then(Url::domain).map(bare) else {
        return false;
    };
    config.hosts.iter().any(|allowed| bare(allowed) == host)
}

/// Whether the repository is on GitHub under one of `ONDEMAND_TRUSTED_OWNERS`, case aside.
pub fn owner_trusted(clone_url: &str, config: &OnDemand) -> bool {
    let url = Url::parse(clone_url)
        .ok()
        .filter(|_| Host::from_url(clone_url) == Host::GitHub);
    let owner = url
        .as_ref()
        .and_then(|url| url.path_segments()?.next())
        .unwrap_or_default();
    !owner.is_empty()
        && config
            .trusted_owners
            .iter()
            .any(|trusted| trusted.trim().eq_ignore_ascii_case(owner))
}

/// The stars the repository needs: `ONDEMAND_MIN_STARS_SEARCH`, or none under a trusted owner.
pub fn min_stars(clone_url: &str, config: &OnDemand) -> i64 {
    match owner_trusted(clone_url, config) {
        true => 0,
        false => config.min_stars_search,
    }
}

/// Whether the library ID passes `ONDEMAND_DENY`, then `ONDEMAND_ALLOW` when that is set. A glob
/// that does not parse admits nothing, so a typo never opens the deny list.
pub fn slug_allowed(slug: &str, config: &OnDemand) -> bool {
    let (Some(deny), Some(allow)) = (globs(&config.deny), globs(&config.allow)) else {
        return false;
    };
    !deny.is_match(slug) && (config.allow.is_empty() || allow.is_match(slug))
}

fn globs(patterns: &[String]) -> Option<GlobSet> {
    let mut set = GlobSetBuilder::new();
    for pattern in patterns {
        set.add(
            GlobBuilder::new(pattern)
                .case_insensitive(true)
                .literal_separator(true)
                .build()
                .ok()?,
        );
    }
    set.build().ok()
}

/// A hash of the settings that decide whether a found repository is refused: `ONDEMAND_HOSTS`,
/// `ONDEMAND_DENY`, `ONDEMAND_ALLOW`, `ONDEMAND_MIN_STARS_SEARCH` and `ONDEMAND_TRUSTED_OWNERS`. A
/// lookup's answer is remembered under it, so changing one of them ends what was remembered.
pub fn fingerprint(config: &OnDemand) -> String {
    let settings = format!(
        "{:?}|{:?}|{:?}|{}|{:?}",
        config.hosts, config.deny, config.allow, config.min_stars_search, config.trusted_owners
    );
    hex::encode(&Sha256::digest(settings)[..8])
}
