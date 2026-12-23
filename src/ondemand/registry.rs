//! Package registries asked by exact name for a package's source repository and homepage. Every
//! field they return is the package author's text, read as untrusted.

use laravel::http::client::reqwest::Url;
use serde_json::Value;

use crate::ingest::{net, register};
use crate::ondemand::name;

/// A registry answer is the latest release's metadata, never a full package history.
const MAX_BYTES: u64 = 256 * 1024;
/// Longer "URLs" in package metadata are not repository links.
const MAX_URL_CHARS: usize = 500;

/// In the order that breaks a tie between registries that disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registry {
    Npm,
    PyPi,
    Crates,
    Packagist,
    RubyGems,
    Go,
}

impl Registry {
    pub const ALL: [Registry; 6] = [
        Registry::Npm,
        Registry::PyPi,
        Registry::Crates,
        Registry::Packagist,
        Registry::RubyGems,
        Registry::Go,
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub registry: Registry,
    /// The `https://host/owner/name` clone URL, when the metadata names a repository.
    pub repo_url: Option<String>,
    pub homepage: Option<String>,
}

/// The package's metadata URL, the name percent-encoded; `None` when no package of that name can
/// exist there (Packagist needs `vendor/package`, Go a module path with a dotted first segment).
pub fn url(registry: Registry, name: &str) -> Option<String> {
    if name::plausible(name) != Some(name) {
        return None;
    }
    let plain = |part: &str| !part.is_empty() && !part.contains(['/', '@']);
    let segments: Vec<String> = match registry {
        Registry::Npm => {
            let scoped = name
                .strip_prefix('@')
                .and_then(|rest| rest.split_once('/'))
                .is_some_and(|(scope, package)| plain(scope) && plain(package));
            if !plain(name) && !scoped {
                return None;
            }
            vec![name.to_owned(), "latest".to_owned()]
        }
        Registry::PyPi if plain(name) => vec![name.to_owned(), "json".to_owned()],
        Registry::Crates
            if name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) =>
        {
            vec![name.to_owned()]
        }
        Registry::Packagist => {
            let (vendor, package) = name.split_once('/')?;
            if !plain(vendor) || !plain(package) {
                return None;
            }
            vec![vendor.to_lowercase(), format!("{}.json", package.to_lowercase())]
        }
        Registry::RubyGems if plain(name) => vec![format!("{name}.json")],
        Registry::Go if name.split('/').next().is_some_and(|host| host.contains('.')) && !name.contains('@') => {
            name.split('/').map(go_escape).chain(["@latest".to_owned()]).collect()
        }
        _ => return None,
    };
    let base = match registry {
        Registry::Npm => "https://registry.npmjs.org",
        Registry::PyPi => "https://pypi.org/pypi",
        Registry::Crates => "https://crates.io/api/v1/crates",
        Registry::Packagist => "https://repo.packagist.org/p2",
        Registry::RubyGems => "https://rubygems.org/api/v1/gems",
        Registry::Go => "https://proxy.golang.org",
    };
    let mut url = Url::parse(base).ok()?;
    url.path_segments_mut().ok()?.extend(&segments);
    Some(url.into())
}

/// The module proxy's case encoding: an uppercase letter becomes `!` and the lowercase letter.
fn go_escape(segment: &str) -> String {
    segment
        .chars()
        .flat_map(|c| match c.is_ascii_uppercase() {
            true => vec!['!', c.to_ascii_lowercase()],
            false => vec![c],
        })
        .collect()
}

/// The repository and homepage in one registry's metadata for `name`: the first repository link
/// that [`clean_repo_url`] accepts, and an https homepage.
pub fn parse(registry: Registry, body: &Value, name: &str) -> Option<Found> {
    if !body.is_object() {
        return None;
    }
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let (repos, homepage) = match registry {
        Registry::Npm => {
            let repository = &body["repository"];
            (
                vec![text(repository), text(&repository["url"])],
                text(&body["homepage"]),
            )
        }
        Registry::PyPi => {
            let info = &body["info"];
            let project_urls = |keys: &[&str]| -> Vec<Option<String>> {
                let urls = info["project_urls"].as_object();
                keys.iter()
                    .map(|key| {
                        urls?
                            .iter()
                            .find(|(label, _)| label.eq_ignore_ascii_case(key))
                            .and_then(|(_, url)| text(url))
                    })
                    .collect()
            };
            let mut repos = project_urls(&["Source", "Source Code", "Repository", "Code", "GitHub"]);
            repos.push(text(&info["home_page"]));
            let homepage = project_urls(&["Homepage", "Documentation"])
                .into_iter()
                .flatten()
                .next()
                .or_else(|| text(&info["home_page"]));
            (repos, homepage)
        }
        Registry::Crates => (
            vec![text(&body["crate"]["repository"])],
            text(&body["crate"]["homepage"]),
        ),
        Registry::Packagist => {
            let latest = &body["packages"][name.to_lowercase()][0];
            (vec![text(&latest["source"]["url"])], text(&latest["homepage"]))
        }
        Registry::RubyGems => (
            ["source_code_uri", "homepage_uri", "bug_tracker_uri"]
                .map(|key| text(&body[key]))
                .to_vec(),
            text(&body["homepage_uri"]),
        ),
        Registry::Go => (vec![text(&body["Origin"]["URL"]), github_module(name)], None),
    };
    Some(Found {
        registry,
        repo_url: repos.iter().flatten().find_map(|url| clean_repo_url(url)),
        homepage: homepage.filter(|url| url.len() <= MAX_URL_CHARS && url.starts_with("https://")),
    })
}

/// `https://github.com/owner/name` for a Go module path under `github.com/`.
fn github_module(module: &str) -> Option<String> {
    let mut parts = module.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some("github.com"), Some(owner), Some(name)) => Some(format!("https://github.com/{owner}/{name}")),
        _ => None,
    }
}

/// The `https://host/owner/name` clone URL of a repository link as package metadata writes it:
/// `git+https://…`, `git://…`, `http://…`, `github:o/r`, `o/r`, `git@github.com:o/r.git`, with any
/// `.git`, `#fragment`, `/tree/…`, `/blob/…` or `/issues…` dropped. Refuses `ssh://`, user info,
/// whitespace, a query, a path that is not `owner/name`, and anything but a URL or shorthand.
pub fn clean_repo_url(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_URL_CHARS || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let shorthand = |prefix: &str, host: &str| raw.strip_prefix(prefix).map(|path| format!("https://{host}/{path}"));
    let https = shorthand("github:", "github.com")
        .or_else(|| shorthand("gitlab:", "gitlab.com"))
        .or_else(|| shorthand("bitbucket:", "bitbucket.org"))
        .or_else(|| {
            let (host, path) = raw.strip_prefix("git@")?.split_once(':')?;
            Some(format!("https://{host}/{path}"))
        })
        .or_else(|| {
            ["git+https://", "git://", "http://", "https://"]
                .iter()
                .find_map(|scheme| raw.strip_prefix(scheme))
                .map(|rest| format!("https://{rest}"))
        })
        .or_else(|| (!raw.contains(':')).then(|| format!("https://github.com/{raw}")))?;
    let url = Url::parse(&https).ok()?;
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() {
        return None;
    }
    let mut segments: Vec<&str> = url.path_segments()?.filter(|segment| !segment.is_empty()).collect();
    if segments
        .get(2)
        .is_some_and(|route| matches!(*route, "tree" | "blob" | "issues" | "-"))
    {
        segments.truncate(2);
    }
    let [owner, name] = segments[..] else {
        return None;
    };
    let authority = match url.port() {
        Some(port) => format!("{}:{port}", url.host_str()?),
        None => url.host_str()?.to_owned(),
    };
    let name = name.strip_suffix(".git").unwrap_or(name);
    register::parse_repo(&format!("https://{authority}/{owner}/{name}"))
        .ok()
        .map(|repo| repo.url)
}

/// The registry's answer for `name`: `Ok(None)` when it has no such package, an error when it
/// did not answer with JSON (callers count that as "this registry did not answer").
pub async fn lookup(registry: Registry, name: &str) -> laravel::Result<Option<Found>> {
    if registry == Registry::Go
        && let Some(repo_url) = github_module(name).as_deref().and_then(clean_repo_url)
    {
        return Ok(Some(Found {
            registry,
            repo_url: Some(repo_url),
            homepage: None,
        }));
    }
    let Some(url) = url(registry, name) else {
        return Ok(None);
    };
    let page = match net::get(&url, MAX_BYTES).await? {
        Ok(page) => page,
        Err(404 | 410) => return Ok(None),
        Err(status) => return Err(laravel::Error::msg(format!("the registry answered {status}"))),
    };
    let body: Value = serde_json::from_slice(&page.body)?;
    Ok(parse(registry, &body, name))
}
