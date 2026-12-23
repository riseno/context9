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

/// Names that registries besides their own also know, and the registry each is the package of:
/// the names agents ask for most, which voting across registries once gave to another
/// ecosystem's package of the same name. A name here is looked up in that registry only.
const ECOSYSTEMS: [(&str, Registry); 18] = [
    ("attrs", Registry::PyPi),
    ("black", Registry::PyPi),
    ("click", Registry::PyPi),
    ("django", Registry::PyPi),
    ("express", Registry::Npm),
    ("fastapi", Registry::PyPi),
    ("flask", Registry::PyPi),
    ("httpx", Registry::PyPi),
    ("markupsafe", Registry::PyPi),
    ("numpy", Registry::PyPi),
    ("pandas", Registry::PyPi),
    ("picocolors", Registry::Npm),
    ("pydantic", Registry::PyPi),
    ("requests", Registry::PyPi),
    ("serde", Registry::Crates),
    ("sinatra", Registry::RubyGems),
    ("tokio", Registry::Crates),
    ("tomli", Registry::PyPi),
];

/// Where the library `name` is: [`resolve_among`] the registry [`ECOSYSTEMS`] names for it, else
/// every registry.
pub async fn resolve(name: &str) -> laravel::Result<Option<Source>> {
    let registries = match ECOSYSTEMS.iter().find(|(known, _)| known.eq_ignore_ascii_case(name)) {
        Some((_, registry)) => std::slice::from_ref(registry),
        None => &Registry::ALL[..],
    };
    resolve_among(name, registries).await
}

/// Where the library `name` is, asking `registries` at once, within `ONDEMAND_RESOLVE_SECONDS` in
/// all. Each registry speaks for its own ecosystem, so they never vote: the repository they name,
/// on an allowed host, or of several the one with the most stars. With none, the llms.txt of the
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
    let repositories = repositories(&found, &config);
    if !repositories.is_empty() {
        let clone_url = most_starred(repositories, left).await?;
        return Ok(clone_url.map(|clone_url| Source::Git {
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

/// The clone URLs of the repositories the registries name on an allowed host, one per library ID
/// (so case and `www.` name one repository), in registry order.
fn repositories(found: &[Found], config: &OnDemand) -> Vec<String> {
    let mut slugs: Vec<String> = Vec::new();
    let mut urls = Vec::new();
    for url in found.iter().filter_map(|found| found.repo_url.as_deref()) {
        if let Ok(repo) = register::parse_repo(url)
            && policy::host_allowed(url, config)
            && !slugs.contains(&repo.slug)
        {
            slugs.push(repo.slug);
            urls.push(url.to_owned());
        }
    }
    urls
}

/// The one repository, or of several the one with the most stars on its host, those the host does
/// not have left out. `None` when the most are tied, or a repository's stars are unknown (a host
/// without stars, or an API that did not answer in time), as no guess may give a name to the
/// wrong library.
async fn most_starred(urls: Vec<String>, left: impl Fn() -> Duration) -> laravel::Result<Option<String>> {
    if let [only] = urls.as_slice() {
        return Ok(Some(only.clone()));
    }
    let records = task::map(urls.iter(), urls.len(), async |url| {
        let found = task::timeout(left(), host::find(url)).await;
        Ok::<_, laravel::Error>(found.ok().and_then(Result::ok))
    })
    .await?;
    let mut starred: Vec<(i64, &String)> = Vec::new();
    for (url, record) in urls.iter().zip(records) {
        match record {
            None => return Ok(None),
            Some(None) => {}
            Some(Some(meta)) => match meta.stars {
                Some(stars) => starred.push((stars, url)),
                None => return Ok(None),
            },
        }
    }
    starred.sort_by_key(|(stars, _)| std::cmp::Reverse(*stars));
    Ok(match starred.as_slice() {
        [(most, url), rest @ ..] if rest.first().is_none_or(|(next, _)| next < most) => Some((*url).clone()),
        _ => None,
    })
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
