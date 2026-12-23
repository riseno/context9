//! Where an unknown library's documentation is: a repository a registry names, else a GitHub
//! search hit, else an llms.txt on a registry's homepage.

use std::time::{Duration, Instant};

use laravel::http::client::reqwest::Url;
use laravel::task;

use crate::config::ondemand::OnDemand;
use crate::ingest::host::{self, Host};
use crate::ingest::{net, register};
use crate::ondemand::registry::{self, Found, Registry, clean_repo_url};
use crate::ondemand::{name, policy};

/// An llms.txt index is a page of links, far below this.
const MAX_LLMS_TXT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Git { clone_url: String },
    Llmstxt { url: String },
}

/// Where the library `name` is, within `ONDEMAND_RESOLVE_SECONDS` in all: every registry is asked
/// at once, and the repository most of them name, on an allowed host, wins (a tie goes to the
/// first in [`Registry::ALL`]). With none, an llms.txt on the first registry homepage; and only
/// for a name no registry knows, a GitHub search hit. A registry that fails or is still asking at
/// the deadline counts as one that does not know the name. Reads only: nothing is stored here.
pub async fn resolve(name: &str) -> laravel::Result<Option<Source>> {
    let config = OnDemand::current();
    let deadline = Instant::now() + Duration::from_secs(config.resolve_seconds);
    let left = || deadline.saturating_duration_since(Instant::now());
    let answers = task::map(Registry::ALL, Registry::ALL.len(), async |registry| {
        let lookup = task::timeout(left(), registry::lookup(registry, name)).await;
        Ok::<_, laravel::Error>(lookup.ok().and_then(Result::ok).flatten())
    })
    .await?;
    let found: Vec<Found> = answers.into_iter().flatten().collect();
    if let Some(clone_url) = most_named(&found, &config) {
        return Ok(Some(Source::Git { clone_url }));
    }
    if let Some(homepage) = found.iter().find_map(|found| found.homepage.as_deref())
        && let Ok(Some(url)) = task::timeout(left(), llms_txt(homepage)).await
    {
        return Ok(Some(Source::Llmstxt { url }));
    }
    if !found.is_empty() {
        return Ok(None);
    }
    let search = task::timeout(left(), github_search(name, config.min_stars_search)).await;
    Ok(search
        .ok()
        .and_then(Result::ok)
        .flatten()
        .map(|clone_url| Source::Git { clone_url }))
}

/// The clone URL of the repository named by the most registries (by library ID, so case and
/// `www.` don't split a vote), of those on an allowed host; `found` is in registry order, so the
/// first of the tied repositories wins.
fn most_named(found: &[Found], config: &OnDemand) -> Option<String> {
    let mut votes: Vec<(String, String, usize)> = Vec::new();
    for url in found.iter().filter_map(|found| found.repo_url.as_deref()) {
        let Ok(repo) = register::parse_repo(url) else {
            continue;
        };
        if !policy::host_allowed(url, config) {
            continue;
        }
        match votes.iter_mut().find(|(slug, _, _)| *slug == repo.slug) {
            Some((_, _, count)) => *count += 1,
            None => votes.push((repo.slug, url.to_owned(), 1)),
        }
    }
    let most = votes.iter().map(|(_, _, count)| *count).max()?;
    votes
        .into_iter()
        .find(|(_, _, count)| *count == most)
        .map(|(_, url, _)| url)
}

/// The clone URL of the most-starred GitHub repository named exactly `name` (case aside) with at
/// least `min_stars`, neither a fork nor archived. Only a name a repository can have is searched.
pub async fn github_search(name: &str, min_stars: i64) -> laravel::Result<Option<String>> {
    if name::plausible(name) != Some(name) || name.contains(['/', '@']) {
        return Ok(None);
    }
    let url = Url::parse_with_params(
        "https://api.github.com/search/repositories",
        [
            ("q", format!("{name} in:name")),
            ("sort", "stars".to_owned()),
            ("per_page", "5".to_owned()),
        ],
    )?;
    let Some(body) = host::github_api(url.as_str()).await? else {
        return Ok(None);
    };
    let items = body["items"].as_array().map(Vec::as_slice).unwrap_or_default();
    Ok(items.iter().find_map(|item| {
        let exact = item["name"]
            .as_str()
            .is_some_and(|found| found.eq_ignore_ascii_case(name));
        let starred = item["stargazers_count"]
            .as_i64()
            .is_some_and(|stars| stars >= min_stars);
        let current = item["fork"] != true && item["archived"] != true;
        (exact && starred && current)
            .then(|| item["html_url"].as_str().and_then(clean_repo_url))
            .flatten()
            .filter(|url| Host::from_url(url) == Host::GitHub)
    }))
}

/// `https://{homepage's host}/llms.txt` when the homepage is a public https URL and that file is
/// there and reads as Markdown (starts with `#`).
pub async fn llms_txt(homepage: &str) -> Option<String> {
    if !homepage.starts_with("https://") {
        return None;
    }
    let (homepage, _) = net::check_url(homepage).await.ok()?;
    let url = homepage.join("/llms.txt").ok()?;
    let page = net::fetch_optional(url.as_str(), MAX_LLMS_TXT_BYTES).await.ok()??;
    let body = String::from_utf8_lossy(&page.body);
    body.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('#')
        .then(|| url.into())
}
