//! Package registries asked by exact name for a package's source repository and homepage. Every
//! field they return is the package author's text, read as untrusted.

use std::time::Duration;

use laravel::http::client::reqwest::Url;
use laravel::task;
use serde_json::Value;

use crate::ingest::{net, register};
use crate::ondemand::name;

/// PyPI, crates.io and Packagist answer with every release: numpy's PyPI answer is 3.8 MB, a
/// popular crate's or Composer package's several hundred KB.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// Longer "URLs" in package metadata are not repository links.
const MAX_URL_CHARS: usize = 500;
/// Maven Central's search often times out where the other registries answer in a second.
const MAVEN_SECONDS: u64 = 3;

/// In the order that breaks a tie between registries that disagree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registry {
    Npm,
    PyPi,
    Crates,
    Packagist,
    RubyGems,
    Go,
    /// `group/artifact`, or a bare artifact through Maven Central's search.
    Maven,
}

impl Registry {
    pub const ALL: [Registry; 7] = [
        Registry::Npm,
        Registry::PyPi,
        Registry::Crates,
        Registry::Packagist,
        Registry::RubyGems,
        Registry::Go,
        Registry::Maven,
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
    let crate_name = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    let go_module = name.split('/').next().is_some_and(|host| host.contains('.')) && !name.contains('@');
    let (base, segments): (&str, Vec<String>) = match registry {
        Registry::Npm => {
            let scoped = name
                .strip_prefix('@')
                .and_then(|rest| rest.split_once('/'))
                .is_some_and(|(scope, package)| plain(scope) && plain(package));
            if !plain(name) && !scoped {
                return None;
            }
            ("https://registry.npmjs.org", vec![name.to_owned(), "latest".to_owned()])
        }
        Registry::PyPi if plain(name) => ("https://pypi.org/pypi", vec![name.to_owned(), "json".to_owned()]),
        Registry::Crates if crate_name => ("https://crates.io/api/v1/crates", vec![name.to_owned()]),
        Registry::Packagist => {
            let (vendor, package) = name.split_once('/')?;
            if !plain(vendor) || !plain(package) {
                return None;
            }
            let path = vec![vendor.to_lowercase(), format!("{}.json", package.to_lowercase())];
            ("https://repo.packagist.org/p2", path)
        }
        Registry::RubyGems if plain(name) => ("https://rubygems.org/api/v1/gems", vec![format!("{name}.json")]),
        Registry::Go if go_module => {
            let path = name.split('/').map(go_escape).chain(["@latest".to_owned()]).collect();
            ("https://proxy.golang.org", path)
        }
        Registry::Maven => return maven_url(name),
        _ => return None,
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
            // Many projects link their repository only as the homepage.
            let mut repos = project_urls(&["Source", "Source Code", "Repository", "Code", "GitHub"]);
            repos.push(text(&info["home_page"]));
            repos.extend(project_urls(&["Homepage"]));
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
        Registry::Maven => return None,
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
    if registry == Registry::Maven {
        return Ok(task::timeout(Duration::from_secs(MAVEN_SECONDS), maven(name))
            .await
            .ok()
            .and_then(Result::ok)
            .flatten());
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

/// A Maven coordinate part: letters, digits, `.`, `_` and `-`.
fn maven_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// `group/artifact`'s `maven-metadata.xml`, or the search for a bare artifact.
fn maven_url(name: &str) -> Option<String> {
    match name.split_once('/') {
        Some((group, artifact)) if maven_part(group) && maven_part(artifact) => Some(format!(
            "https://repo1.maven.org/maven2/{}/{artifact}/maven-metadata.xml",
            group.replace('.', "/")
        )),
        None if maven_part(name) => Url::parse_with_params(
            "https://search.maven.org/solrsearch/select",
            [
                ("q", format!("a:\"{name}\"")),
                ("rows", "20".to_owned()),
                ("wt", "json".to_owned()),
            ],
        )
        .ok()
        .map(String::from),
        _ => None,
    }
}

/// The `<scm>` repository of the latest release's POM. A bare artifact name is taken only for the
/// artifact whose group is that name or ends with it (`junit:junit`, `com.google.guava:guava`), as
/// many unrelated groups publish an artifact of a popular name.
async fn maven(name: &str) -> laravel::Result<Option<Found>> {
    let Some(url) = maven_url(name) else {
        return Ok(None);
    };
    let Some(page) = net::fetch_optional(&url, MAX_BYTES).await? else {
        return Ok(None);
    };
    let body = String::from_utf8_lossy(&page.body);
    let (group, artifact, version) = match name.split_once('/') {
        Some((group, artifact)) => {
            let version = element(&body, "release").or_else(|| element(&body, "latest"));
            (group.to_owned(), artifact.to_owned(), version.map(str::to_owned))
        }
        None => {
            let search: Value = serde_json::from_str(&body)?;
            let doc = search["response"]["docs"].as_array().and_then(|docs| {
                docs.iter().find(|doc| {
                    let group = doc["g"].as_str().unwrap_or_default();
                    doc["a"] == name && (group == name || group.ends_with(&format!(".{name}")))
                })
            });
            let Some(doc) = doc else {
                return Ok(None);
            };
            let text = |key: &str| doc[key].as_str().unwrap_or_default().to_owned();
            (text("g"), text("a"), Some(text("latestVersion")))
        }
    };
    let Some(version) = version.filter(|version| maven_part(version)) else {
        return Ok(None);
    };
    if !maven_part(&group) || !maven_part(&artifact) {
        return Ok(None);
    }
    let pom = format!(
        "https://repo1.maven.org/maven2/{}/{artifact}/{version}/{artifact}-{version}.pom",
        group.replace('.', "/")
    );
    let Some(pom) = net::fetch_optional(&pom, MAX_BYTES).await? else {
        return Ok(None);
    };
    // ponytail: text scan, not an XML parser; ceiling: an scm url that lives in a parent POM.
    let pom = String::from_utf8_lossy(&pom.body);
    Ok(Some(Found {
        registry: Registry::Maven,
        repo_url: element(&pom, "scm")
            .and_then(|scm| element(scm, "url"))
            .and_then(clean_repo_url),
        homepage: None,
    }))
}

/// The trimmed text between the first `<tag>` and the `</tag>` after it.
fn element<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = start + xml[start..].find(&format!("</{tag}>"))?;
    Some(xml[start..end].trim())
}
