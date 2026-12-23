//! Where an unknown library's documentation is: a repository a registry names, else an llms.txt
//! on a registry's homepage, else a GitHub search hit.

use std::time::{Duration, Instant};

use laravel::http::client::reqwest::Url;
use laravel::task;

use crate::config::ondemand::OnDemand;
use crate::ingest::host::{self, Host};
use crate::ingest::{net, register};
use crate::models::FoundVia;
use crate::ondemand::registry::{self, Found, Registry, clean_repo_url};
use crate::ondemand::{name, policy};

/// An llms.txt index is a page of links, far below this.
const MAX_LLMS_TXT_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// Found as `found_via` says: [`FoundVia::Registry`] or [`FoundVia::Search`].
    Git {
        clone_url: String,
        found_via: FoundVia,
    },
    Llmstxt {
        url: String,
    },
}

/// Where the library `name` is: [`resolve_among`] every registry.
pub async fn resolve(name: &str) -> laravel::Result<Option<Source>> {
    resolve_among(name, &Registry::ALL).await
}

/// Where the library `name` is, asking `registries` at once, within `ONDEMAND_RESOLVE_SECONDS` in
/// all. Each registry speaks for its own ecosystem, so they never vote: of the repositories they
/// name on an allowed host, the one [`pick`] picks. With none, the llms.txt of the
/// homepage when one registry alone knows the name; and only for a name no registry knows, a
/// GitHub search hit. A registry that fails or is still asking at the deadline counts as one that
/// does not know the name. Reads only: nothing is stored here.
pub async fn resolve_among(name: &str, registries: &[Registry]) -> laravel::Result<Option<Source>> {
    let config = OnDemand::current();
    let deadline = Instant::now() + Duration::from_secs(config.resolve_seconds);
    let left = || deadline.saturating_duration_since(Instant::now());
    let answers = task::map(registries.iter().copied(), registries.len().max(1), async |registry| {
        let lookup = task::timeout(left(), registry::lookup(registry, name)).await;
        Ok::<_, laravel::Error>(lookup.ok().and_then(Result::ok).flatten())
    })
    .await?;
    let found: Vec<Found> = answers.into_iter().flatten().collect();
    let candidates = candidates(name, &found, &config);
    if !candidates.is_empty() {
        let candidates = with_stars(candidates, left).await?;
        return Ok(pick(candidates, config.min_stars_search).map(|clone_url| Source::Git {
            clone_url,
            found_via: FoundVia::Registry,
        }));
    }
    if let [only] = found.as_slice() {
        let homepage = only.homepage.as_deref().unwrap_or_default();
        if let Ok(Some(url)) = task::timeout(left(), llms_txt(homepage)).await {
            return Ok(Some(Source::Llmstxt { url }));
        }
    }
    if !found.is_empty() {
        return Ok(None);
    }
    let search = task::timeout(left(), github_search(name, config.min_stars_search)).await;
    Ok(search.ok().and_then(Result::ok).flatten().map(|clone_url| Source::Git {
        clone_url,
        found_via: FoundVia::Search,
    }))
}

/// A repository a registry names, as [`pick`] weighs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    /// The repository's name is the asked one ([`name::names_id`]).
    pub name_matches: bool,
    /// On its host; `None` when the host did not say in time.
    pub stars: Option<i64>,
}

/// The repositories the registries name on an allowed host, one per library ID (so case and
/// `www.` name one repository), in registry order; stars not asked yet.
fn candidates(name: &str, found: &[Found], config: &OnDemand) -> Vec<Candidate> {
    let mut slugs: Vec<String> = Vec::new();
    let mut candidates = Vec::new();
    for url in found.iter().filter_map(|found| found.repo_url.as_deref()) {
        if let Ok(repo) = register::parse_repo(url)
            && policy::host_allowed(url, config)
            && !slugs.contains(&repo.slug)
        {
            candidates.push(Candidate {
                url: url.to_owned(),
                name_matches: name::names_id(name, &repo.slug),
                stars: None,
            });
            slugs.push(repo.slug);
        }
    }
    candidates
}

/// Each candidate's stars from its host, unless there is only one; a repository the host does not
/// have is left out.
async fn with_stars(candidates: Vec<Candidate>, left: impl Fn() -> Duration) -> laravel::Result<Vec<Candidate>> {
    if candidates.len() == 1 {
        return Ok(candidates);
    }
    let records = task::map(candidates.iter(), candidates.len(), async |candidate| {
        let found = task::timeout(left(), host::find(&candidate.url)).await;
        Ok::<_, laravel::Error>(found.ok().and_then(Result::ok))
    })
    .await?;
    Ok(candidates
        .into_iter()
        .zip(records)
        .filter_map(|(candidate, record)| match record {
            Some(None) => None,
            Some(Some(meta)) => Some(Candidate {
                stars: meta.stars,
                ..candidate
            }),
            None => Some(candidate),
        })
        .collect())
}

/// The only candidate; of several, among those named like the package (all of them when none is),
/// the one with at least twice the runner-up's stars. Unknown stars count as 0, and the winner of
/// a contest with unknown stars needs `min_stars` too. `None` otherwise: no answer is better than
/// a name given to the wrong library.
pub fn pick(mut candidates: Vec<Candidate>, min_stars: i64) -> Option<String> {
    if candidates.len() == 1 {
        return candidates.pop().map(|candidate| candidate.url);
    }
    if candidates.iter().any(|candidate| candidate.name_matches) {
        candidates.retain(|candidate| candidate.name_matches);
    }
    let unknown = candidates.iter().any(|candidate| candidate.stars.is_none());
    let stars = |candidate: &Candidate| candidate.stars.unwrap_or(0);
    candidates.sort_by_key(|candidate| std::cmp::Reverse(stars(candidate)));
    let (winner, runner_up) = match candidates.as_slice() {
        [] => return None,
        [only] => (only, None),
        [first, second, ..] => (first, Some(stars(second))),
    };
    let most = stars(winner);
    let leads = runner_up.is_none_or(|next| most > next && most >= next.saturating_mul(2));
    (leads && (!unknown || most >= min_stars)).then(|| winner.url.clone())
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
