//! The operator's limits on what may be indexed on demand.

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use laravel::http::client::reqwest::Url;

use crate::config::ondemand::OnDemand;

/// Whether the clone URL's host is one of `ONDEMAND_HOSTS`, exactly, `www.` aside.
pub fn host_allowed(clone_url: &str, config: &OnDemand) -> bool {
    let bare = |host: &str| host.to_ascii_lowercase().trim_start_matches("www.").to_owned();
    let Some(host) = Url::parse(clone_url).ok().and_then(|url| url.host_str().map(bare)) else {
        return false;
    };
    config.hosts.iter().any(|allowed| bare(allowed) == host)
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
