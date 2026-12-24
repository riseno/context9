//! Where an unknown library's documentation is: a repository a registry names, else (with
//! `ONDEMAND_LLMSTXT`) an llms.txt on a registry's homepage, else a GitHub search hit.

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

/// What [`resolve_among`] found for a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Found(Source),
    /// Everyone asked answered, and nothing they named is the library.
    Unknown,
    /// Nothing found, but a registry or the GitHub API did not answer (a rate limit, a 5xx, a
    /// timeout, DNS), so the library may well be there.
    Unanswered,
}

/// Where the library `name` is: [`resolve_among`] every registry.
pub async fn resolve(name: &str) -> laravel::Result<Resolved> {
    resolve_among(name, &Registry::ALL).await
}

/// Where the library `name` is, asking `registries` at once, within `ONDEMAND_RESOLVE_SECONDS` in
/// all. Each registry speaks for its own ecosystem, so they never vote: of the repositories they
/// name on an allowed host, the one [`pick`] picks. With none, the llms.txt of the homepage when
/// one registry alone knows the name and `ONDEMAND_LLMSTXT` is on; and only for a name no
/// registry knows, a GitHub search hit. A registry that fails or is still asking at half the time
/// counts as one that does not know the name, so the stars of what the others named are read in
/// the rest; but when nothing is found, any registry or GitHub API call that did not answer makes
/// the answer [`Resolved::Unanswered`]. Reads only: nothing is stored here.
pub async fn resolve_among(name: &str, registries: &[Registry]) -> laravel::Result<Resolved> {
    let config = OnDemand::current();
    let bound = Duration::from_secs(config.resolve_seconds);
    let started = Instant::now();
    let deadline = started + bound;
    let left = || deadline.saturating_duration_since(Instant::now());
    let answers = task::map(registries.iter().copied(), registries.len().max(1), async |registry| {
        let half_left = (started + bound / 2).saturating_duration_since(Instant::now());
        let lookup = task::timeout(half_left, registry::lookup(registry, name)).await;
        Ok::<_, laravel::Error>(lookup.ok().and_then(Result::ok))
    })
    .await?;
    let registries_answered = answers.iter().all(Option::is_some);
    let miss = |answered: bool| match answered {
        true => Resolved::Unknown,
        false => Resolved::Unanswered,
    };
    let found: Vec<Found> = answers.into_iter().flatten().flatten().collect();
    let candidates = candidates(name, &found, &config);
    if !candidates.is_empty() {
        let (candidates, stars_read) = with_stars(candidates, left).await?;
        return Ok(match pick(candidates, config.min_stars_search) {
            Some(clone_url) => Resolved::Found(Source::Git {
                clone_url,
                found_via: FoundVia::Registry,
            }),
            None => miss(registries_answered && stars_read),
        });
    }
    if config.llmstxt
        && let [only] = found.as_slice()
    {
        let homepage = only.homepage.as_deref().unwrap_or_default();
        if let Ok(Some(url)) = task::timeout(left(), llms_txt(homepage)).await {
            return Ok(Resolved::Found(Source::Llmstxt { url }));
        }
    }
    if !found.is_empty() {
        return Ok(miss(registries_answered));
    }
    let search = task::timeout(left(), github_search(name, config.min_stars_search)).await;
    Ok(match search {
        Ok(Ok(Some(clone_url))) => Resolved::Found(Source::Git {
            clone_url,
            found_via: FoundVia::Search,
        }),
        Ok(Ok(None)) => miss(registries_answered),
        _ => Resolved::Unanswered,
    })
}

/// [`FoundVia::Registry`] when a registry names the repository as a package's: the registries are
/// asked for its name and its `owner/name` (Packagist's form) within half of
/// `ONDEMAND_RESOLVE_SECONDS`, as [`resolve_among`] asks them, and one that does not answer in
/// time names nothing. Reads only.
pub async fn registry_names_repo(url: &str) -> Option<FoundVia> {
    let repo = register::parse_repo(url).ok()?;
    let owner = repo.url.rsplit('/').nth(1)?;
    let names = [repo.name.clone(), format!("{owner}/{}", repo.name)];
    let asks: Vec<(Registry, String)> = Registry::ALL
        .iter()
        .flat_map(|registry| names.iter().map(|name| (*registry, name.clone())))
        .collect();
    let half = Duration::from_secs(OnDemand::current().resolve_seconds) / 2;
    let answers = task::map(asks, names.len() * Registry::ALL.len(), async |(registry, name)| {
        let lookup = task::timeout(half, registry::lookup(registry, &name)).await;
        Ok::<_, laravel::Error>(lookup.ok().and_then(Result::ok).flatten())
    })
    .await
    .ok()?;
    answers
        .iter()
        .flatten()
        .filter_map(|found| found.repo_url.as_deref())
        .any(|named| register::parse_repo(named).is_ok_and(|named| named.slug == repo.slug))
        .then_some(FoundVia::Registry)
}

/// A repository a registry names, as [`pick`] weighs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub url: String,
    /// The repository's name is the asked one ([`name::names_id`]).
    pub name_matches: bool,
    /// On its host; `None` when the host did not say in time.
    pub stars: Option<i64>,
    /// Under an owner in `ONDEMAND_TRUSTED_OWNERS`, so it needs no `min_stars`, only its host's answer.
    pub trusted: bool,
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
                trusted: policy::owner_trusted(url, config),
            });
            slugs.push(repo.slug);
        }
    }
    candidates
}

/// Each candidate's stars from its host, and whether every host answered; a repository the host
/// does not have is left out.
async fn with_stars(
    candidates: Vec<Candidate>,
    left: impl Fn() -> Duration,
) -> laravel::Result<(Vec<Candidate>, bool)> {
    let records = task::map(candidates.iter(), candidates.len(), async |candidate| {
        let found = task::timeout(left(), host::find(&candidate.url)).await;
        Ok::<_, laravel::Error>(found.ok().and_then(Result::ok))
    })
    .await?;
    let answered = records.iter().all(Option::is_some);
    let candidates = candidates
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
        .collect();
    Ok((candidates, answered))
}

/// A repository named like the package is weighed before others with more stars, but never
/// before one with this many times its stars.
const NAME_MATCH_RATIO: i64 = 10;

/// Of the candidates with at least `min_stars` (unknown stars count as 0, so a host that gives
/// none, as Bitbucket, never clears it) or a trusted owner whose host answered (so the repository
/// is there), the one with at least twice the runner-up's stars.
/// Those named like the package are weighed alone, unless another has ten times the stars of
/// the best of them: `regex` is rust-lang/regex, not GraalVM's regex artifact with five times its
/// stars, while `openai` is not a 128-star crate. `None` otherwise: no answer is better than a
/// name given to the wrong library.
pub fn pick(mut candidates: Vec<Candidate>, min_stars: i64) -> Option<String> {
    let stars = |candidate: &Candidate| candidate.stars.unwrap_or(0);
    candidates.retain(|candidate| (candidate.trusted && candidate.stars.is_some()) || stars(candidate) >= min_stars);
    candidates.sort_by_key(|candidate| std::cmp::Reverse(stars(candidate)));
    let top = candidates.first().map(stars)?;
    if candidates
        .iter()
        .find(|candidate| candidate.name_matches)
        .is_some_and(|named| stars(named).saturating_mul(NAME_MATCH_RATIO) > top)
    {
        candidates.retain(|candidate| candidate.name_matches);
    }
    let (winner, runner_up) = match candidates.as_slice() {
        [] => return None,
        [only] => (only, None),
        [first, second, ..] => (first, Some(stars(second))),
    };
    let most = stars(winner);
    runner_up
        .is_none_or(|next| most > next && most >= next.saturating_mul(2))
        .then(|| winner.url.clone())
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
