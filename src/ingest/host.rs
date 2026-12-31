//! Where a git repository is hosted: links to its files and its public metadata.

use std::time::Duration;

use laravel::http::client::{self, reqwest, reqwest::Url};
use laravel::task;
use laravel::time::Timestamp;
use serde_json::Value;

use crate::catalogue::counters::{self, Counter};
use crate::config::ingest::Ingest;
use crate::config::ondemand::OnDemand;
use crate::ingest::{license, net};
use crate::observability::ops;

const MAX_BYTES: u64 = 1_000_000;
/// A batch of repositories' root trees runs to about a megabyte.
const GRAPHQL_MAX_BYTES: u64 = 8_000_000;
/// Between the calls of a survey of many repositories.
pub const SURVEY_PAUSE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Host {
    GitHub,
    GitLab,
    Bitbucket,
    Other,
}

impl Host {
    /// Exactly github.com, gitlab.com or bitbucket.org, with or without `www.`.
    pub fn from_url(url: &str) -> Host {
        let host = Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase));
        match host.as_deref().map(|host| host.strip_prefix("www.").unwrap_or(host)) {
            Some("github.com") => Host::GitHub,
            Some("gitlab.com") => Host::GitLab,
            Some("bitbucket.org") => Host::Bitbucket,
            _ => Host::Other,
        }
    }

    /// The file's page on the host, with the path percent-encoded. Bitbucket pages take no anchor.
    pub fn blob_url(self, base: &str, sha: &str, path: &str, anchor: Option<&str>) -> String {
        let Ok(mut url) = Url::parse(base) else {
            // A local path (`INGEST_ALLOW_LOCAL`) is no URL to link to.
            return format!("{base}/blob/{sha}/{path}");
        };
        let route: &[&str] = match self {
            Host::GitLab => &["-", "blob"],
            Host::Bitbucket => &["src"],
            Host::GitHub | Host::Other => &["blob"],
        };
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().extend(route).push(sha).extend(path.split('/'));
        }
        url.set_fragment(anchor.filter(|_| self != Host::Bitbucket));
        url.into()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RepoMeta {
    pub description: Option<String>,
    pub stars: Option<i64>,
    pub default_branch: Option<String>,
    /// An SPDX identifier.
    pub license: Option<String>,
    pub archived: bool,
    pub created_at: Option<Timestamp>,
    /// GitHub only: a repository the token can see that is not public.
    pub private: bool,
    /// GitHub only: the whole history's size, in KiB.
    pub size_kb: Option<i64>,
    /// GitHub only: the `owner/name` it goes by.
    pub full_name: Option<String>,
}

/// The repository's description, stars, default branch, license and creation time from its host's
/// public API.
/// Other hosts give `RepoMeta::default()` without any request. Callers treat an error as a warning.
pub async fn metadata(repo_url: &str) -> laravel::Result<RepoMeta> {
    Ok(find(repo_url).await?.unwrap_or_default())
}

/// [`metadata`], or `None` when the host's API says there is no such repository.
pub async fn find(repo_url: &str) -> laravel::Result<Option<RepoMeta>> {
    look_up(repo_url, Ask::Serve).await
}

/// [`find`] for a check that writes nothing: it follows a renamed GitHub repository to where it is
/// now, and keeps no count of the token's calls.
pub async fn survey(repo_url: &str) -> laravel::Result<Option<RepoMeta>> {
    look_up(repo_url, Ask::Survey).await
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Serve,
    Survey,
}

/// What GitHub answered.
enum Answer {
    Found(Option<Value>),
    Moved(String),
}

async fn look_up(repo_url: &str, ask: Ask) -> laravel::Result<Option<RepoMeta>> {
    let host = Host::from_url(repo_url);
    let Some((owner, name)) = owner_and_name(repo_url) else {
        return Ok(Some(RepoMeta::default()));
    };
    let api = match host {
        Host::GitHub => format!("https://api.github.com/repos/{owner}/{name}"),
        Host::GitLab => format!("https://gitlab.com/api/v4/projects/{owner}%2F{name}?license=true"),
        Host::Bitbucket => format!("https://api.bitbucket.org/2.0/repositories/{owner}/{name}"),
        Host::Other => return Ok(Some(RepoMeta::default())),
    };
    let body = match host {
        Host::GitHub => match github_request(&api, ask).await? {
            Answer::Found(body) => body,
            Answer::Moved(to) => {
                task::sleep(SURVEY_PAUSE).await;
                match github_request(&to, ask).await? {
                    Answer::Found(body) => body,
                    Answer::Moved(_) => return Err(laravel::Error::msg("the repository moved twice")),
                }
            }
        },
        _ => match net::fetch_optional(&api, MAX_BYTES).await? {
            Some(page) => Some(serde_json::from_slice(&page.body)?),
            None => None,
        },
    };
    let Some(body) = body else {
        return Ok(None);
    };
    let text = |value: &Value| -> Option<String> {
        let text = value.as_str()?.trim();
        (!text.is_empty()).then(|| text.chars().take(500).collect())
    };
    let created_at = |value: &Value| value.as_str().and_then(|at| at.parse().ok());
    Ok(Some(match host {
        Host::GitHub => RepoMeta {
            description: text(&body["description"]),
            stars: body["stargazers_count"].as_i64(),
            default_branch: text(&body["default_branch"]),
            license: body["license"]["spdx_id"]
                .as_str()
                .filter(|id| *id != "NOASSERTION")
                .map(|id| license::known(id).unwrap_or(id).to_owned()),
            archived: body["archived"].as_bool().unwrap_or(false),
            created_at: created_at(&body["created_at"]),
            private: body["private"].as_bool().unwrap_or(false),
            size_kb: body["size"].as_i64(),
            full_name: text(&body["full_name"]),
        },
        Host::GitLab => RepoMeta {
            description: text(&body["description"]),
            stars: body["star_count"].as_i64(),
            default_branch: text(&body["default_branch"]),
            license: body["license"]["key"]
                .as_str()
                .and_then(license::known)
                .map(str::to_owned),
            created_at: created_at(&body["created_at"]),
            ..RepoMeta::default()
        },
        // Bitbucket has no stars and no license field.
        Host::Bitbucket | Host::Other => RepoMeta {
            description: text(&body["description"]),
            default_branch: text(&body["mainbranch"]["name"]),
            created_at: created_at(&body["created_on"]),
            ..RepoMeta::default()
        },
    }))
}

/// A GitHub API answer, `None` for a 404, refused past 1 MB as `net` refuses one. With
/// `GITHUB_TOKEN` set the request carries it as a bearer token: through the HTTP client directly,
/// as `net` sends no headers, to api.github.com only, following no redirect, and within
/// `INGEST_HTTP_TIMEOUT_SECONDS` in all; the calls GitHub says the token has left this hour are
/// kept for the operator (`ops::snapshot`). Without one, through `net` like any other request.
pub async fn github_api(url: &str) -> laravel::Result<Option<Value>> {
    match github_request(url, Ask::Serve).await? {
        Answer::Found(body) => Ok(body),
        Answer::Moved(_) => Err(laravel::Error::msg("the request was redirected")),
    }
}

async fn github_request(url: &str, ask: Ask) -> laravel::Result<Answer> {
    let token = OnDemand::current().github_token;
    if ask == Ask::Serve {
        counters::count(Counter::GithubApi, 1).await;
    }
    if token.is_empty() {
        return Ok(Answer::Found(match net::fetch_optional(url, MAX_BYTES).await? {
            Some(page) => Some(serde_json::from_slice(&page.body)?),
            None => None,
        }));
    }
    if !url.starts_with("https://api.github.com/") {
        return Err(laravel::Error::msg("the GitHub token is only sent to api.github.com"));
    }
    let timeout = Duration::from_secs(Ingest::current().http_timeout_seconds);
    let answer = async {
        let response = client::get(url)
            .token(&token)
            .user_agent(net::USER_AGENT)
            .timeout(timeout)
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()))
            .stream()
            .await?;
        // The search API has a limit of its own, of 30 a minute.
        if ask == Ask::Serve && response.header("x-ratelimit-resource") == Some("core") {
            note_remaining(&response).await;
        }
        match response.status().as_u16() {
            404 => Ok(Answer::Found(None)),
            // GitHub answers 403 for one repository it will not show too; these say it is the token.
            status
                if status == 429
                    || status == 403
                        && (response.header("x-ratelimit-remaining") == Some("0")
                            || response.header("retry-after").is_some()) =>
            {
                Err(RateLimited(format!("status {status}")).into())
            }
            301 if ask == Ask::Survey => match response.header("location") {
                Some(to) => Ok(Answer::Moved(to.to_owned())),
                None => Err(laravel::Error::msg("moved, to nowhere named")),
            },
            status if status >= 300 => Err(laravel::Error::msg(format!("request failed with status {status}"))),
            _ => Ok(Answer::Found(Some(serde_json::from_slice(
                &net::body_within(response, MAX_BYTES).await?,
            )?))),
        }
    };
    // The client's timeout bounds each wait for more of a streamed body, not the whole of it.
    task::timeout(timeout, answer)
        .await
        .map_err(|_| laravel::Error::msg(format!("request timed out after {} seconds", timeout.as_secs())))?
}

/// GitHub wants to be left alone.
#[derive(Debug, thiserror::Error)]
#[error("GitHub's rate limit refused the request: {0}")]
pub struct RateLimited(pub String);

/// The answer of GitHub's GraphQL API, `errors` and all: a repository it cannot read is null
/// beside the others' data. The token rules of [`github_api`], but it answers nobody without one.
/// A dry run is not counted.
pub async fn github_graphql(query: &str, dry_run: bool) -> laravel::Result<Value> {
    let token = OnDemand::current().github_token;
    if token.is_empty() {
        return Err(laravel::Error::msg("GitHub's GraphQL API needs GITHUB_TOKEN"));
    }
    if !dry_run {
        counters::count(Counter::GithubGraphql, 1).await;
    }
    let timeout = Duration::from_secs(Ingest::current().http_timeout_seconds);
    let answer = async {
        let response = client::post("https://api.github.com/graphql")
            .json(serde_json::json!({ "query": query }))
            .token(&token)
            .user_agent(net::USER_AGENT)
            .timeout(timeout)
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()))
            .stream()
            .await?;
        // Its points are not the REST calls the operator's figure counts, so they are not noted.
        let status = response.status().as_u16();
        if matches!(status, 403 | 429) {
            return Err(RateLimited(format!("status {status}")).into());
        }
        if status >= 300 {
            return Err(laravel::Error::msg(format!("request failed with status {status}")));
        }
        Ok(serde_json::from_slice(
            &net::body_within(response, GRAPHQL_MAX_BYTES).await?,
        )?)
    };
    task::timeout(timeout, answer)
        .await
        .map_err(|_| laravel::Error::msg(format!("request timed out after {} seconds", timeout.as_secs())))?
}

/// Keeps GitHub's count of the calls the token has left, for the operator.
async fn note_remaining(response: &client::StreamedResponse) {
    if let Some(left) = response
        .header("x-ratelimit-remaining")
        .and_then(|left| left.parse().ok())
    {
        let resets_at = response.header("x-ratelimit-reset").and_then(|at| at.parse().ok());
        ops::note_github_remaining(left, resets_at).await;
    }
}

/// The repository's owner and name, when they are plain enough to put in an API path.
pub(crate) fn owner_and_name(repo_url: &str) -> Option<(String, String)> {
    let url = Url::parse(repo_url).ok()?;
    let segments: Vec<&str> = url.path_segments()?.filter(|segment| !segment.is_empty()).collect();
    let [owner, name] = segments[..] else {
        return None;
    };
    let name = name.strip_suffix(".git").unwrap_or(name);
    let plain = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (plain(owner) && plain(name)).then(|| (owner.to_owned(), name.to_owned()))
}
