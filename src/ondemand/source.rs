//! Where an unknown library's documentation is: a repository a registry names, else a GitHub
//! search hit, else an llms.txt on a registry's homepage.

use laravel::http::client::reqwest::Url;

use crate::ingest::host::{self, Host};
use crate::ingest::net;
use crate::ondemand::name;
use crate::ondemand::registry::clean_repo_url;

/// An llms.txt index is a page of links, far below this.
const MAX_LLMS_TXT_BYTES: u64 = 64 * 1024;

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
