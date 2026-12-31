//! Package registries asked by exact name for a package's source repository and homepage. Every
//! field they return is the package author's text, read as untrusted.

use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::time::Duration;

use laravel::http::client::reqwest::Url;
use laravel::task;
use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::ingest::{net, register};
use crate::ondemand::name;

const MIB: u64 = 1024 * 1024;
/// Longer "URLs" in package metadata are not repository links.
const MAX_URL_CHARS: usize = 500;
/// Maven Central's search often times out where the other registries answer in a second.
const MAVEN_SECONDS: u64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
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

    /// The name lists and `library_packages` write it by.
    pub fn key(self) -> &'static str {
        match self {
            Registry::Npm => "npm",
            Registry::PyPi => "pypi",
            Registry::Crates => "crates",
            Registry::Packagist => "packagist",
            Registry::RubyGems => "rubygems",
            Registry::Go => "go",
            Registry::Maven => "maven",
        }
    }

    /// The most of an answer read. PyPI, crates.io and Packagist answer with every release (numpy
    /// on PyPI 3.8 MB, aws/aws-sdk-php on Packagist 1.7 MB, a popular crate 0.5 MB); npm's
    /// `/latest`, RubyGems and the Go proxy with one version, of a few KB.
    fn max_bytes(self) -> u64 {
        match self {
            Registry::PyPi => 8 * MIB,
            Registry::Packagist => 4 * MIB,
            Registry::Crates => 2 * MIB,
            Registry::Maven => MIB,
            Registry::Npm => MIB / 2,
            Registry::RubyGems | Registry::Go => MIB / 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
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
/// that [`clean_repo_url`] accepts, and an https homepage. A link from the registry's repository
/// field is taken as it is; a homepage, which many projects point at their repository, only when
/// the repository has the package's name. `None` for an answer that is not that registry's JSON.
/// Only the fields read are kept, so an answer of any shape costs about its size.
pub fn parse(registry: Registry, body: &[u8], name: &str) -> Option<Found> {
    let (repos, homepages, homepage) = match registry {
        Registry::Npm => {
            let latest: NpmLatest = serde_json::from_slice(body).ok()?;
            (vec![latest.repository.0], vec![], latest.homepage.0)
        }
        Registry::PyPi => {
            let info = serde_json::from_slice::<PyPi>(body).ok()?.info;
            let urls = info.project_urls.unwrap_or_default().0;
            let project_urls = |labels: &[&str]| -> Vec<Option<String>> {
                labels
                    .iter()
                    .map(|label| {
                        urls.iter()
                            .find(|(found, _)| found.eq_ignore_ascii_case(label))
                            .map(|(_, url)| url.clone())
                    })
                    .collect()
            };
            let mut homepages = vec![info.home_page.0.clone()];
            homepages.extend(project_urls(&["Homepage"]));
            let homepage = project_urls(&["Homepage", "Documentation"])
                .into_iter()
                .flatten()
                .next()
                .or(info.home_page.0);
            (project_urls(&PROJECT_URL_LABELS[..6]), homepages, homepage)
        }
        Registry::Crates => {
            let found = serde_json::from_slice::<Crates>(body).ok()?.krate;
            (vec![found.repository.0], vec![], found.homepage.0)
        }
        Registry::Packagist => {
            let packages = serde_json::from_slice::<Packagist>(body).ok()?.packages;
            let latest = packages
                .get(&name.to_lowercase())
                .and_then(|versions| versions.0.as_ref());
            (
                vec![latest.and_then(|latest| latest.source.0.clone())],
                vec![],
                latest.and_then(|latest| latest.homepage.0.clone()),
            )
        }
        Registry::RubyGems => {
            let gem: RubyGem = serde_json::from_slice(body).ok()?;
            (
                vec![gem.source_code_uri.0],
                vec![gem.homepage_uri.0.clone(), gem.bug_tracker_uri.0],
                gem.homepage_uri.0,
            )
        }
        Registry::Go => {
            let latest: GoLatest = serde_json::from_slice(body).ok()?;
            (vec![latest.origin.0, github_module(name)], vec![], None)
        }
        Registry::Maven => return None,
    };
    let package = name.rsplit('/').next().unwrap_or(name);
    let named = |url: &String| {
        clean_repo_url(url)
            .filter(|url| register::parse_repo(url).is_ok_and(|repo| name::names_id(package, &repo.slug)))
    };
    Some(Found {
        repo_url: repos
            .iter()
            .flatten()
            .find_map(|url| clean_repo_url(url))
            .or_else(|| homepages.iter().flatten().find_map(named)),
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
/// `.git`, `#fragment`, `/tree/…`, `/blob/…`, `/issues…`, `/tags`, `/releases/…` or `/archive/…`
/// dropped. Refuses `ssh://`, user info, whitespace, a query, a port, a host that is an address or
/// ends in a dot, a path that is not `owner/name`, and anything but a URL or shorthand.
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
    if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.port().is_some() {
        return None;
    }
    let host = url.domain().filter(|host| !host.ends_with('.'))?;
    let mut segments: Vec<&str> = url.path_segments()?.filter(|segment| !segment.is_empty()).collect();
    if segments.get(2).is_some_and(|route| {
        matches!(
            *route,
            "tree" | "blob" | "issues" | "tags" | "releases" | "archive" | "-"
        )
    }) {
        segments.truncate(2);
    }
    let [owner, name] = segments[..] else {
        return None;
    };
    let name = name.strip_suffix(".git").unwrap_or(name);
    register::parse_repo(&format!("https://{host}/{owner}/{name}"))
        .ok()
        .map(|repo| repo.url)
}

/// The registry's answer for `name`: `Ok(None)` when it has no such package, an error when it
/// did not answer, in time or with its JSON (callers count that as "this registry did not answer").
pub async fn lookup(registry: Registry, name: &str) -> laravel::Result<Option<Found>> {
    if registry == Registry::Go
        && let Some(repo_url) = github_module(name).as_deref().and_then(clean_repo_url)
    {
        return Ok(Some(Found {
            repo_url: Some(repo_url),
            homepage: None,
        }));
    }
    if registry == Registry::Maven {
        return task::timeout(Duration::from_secs(MAVEN_SECONDS), maven(name))
            .await
            .map_err(|_| laravel::Error::msg("Maven Central did not answer in time"))?;
    }
    let Some(url) = url(registry, name) else {
        return Ok(None);
    };
    let page = match net::get(&url, registry.max_bytes()).await? {
        Ok(page) => page,
        Err(404 | 410) => return Ok(None),
        Err(status) => return Err(laravel::Error::msg(format!("the registry answered {status}"))),
    };
    parse(registry, &page.body, name)
        .map(Some)
        .ok_or_else(|| laravel::Error::msg("the registry did not answer with its JSON"))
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

/// Group prefixes Maven Central gives anyone with an account on that host.
const SELF_SERVICE_GROUPS: [&str; 6] = [
    "io.github.",
    "com.github.",
    "io.gitlab.",
    "com.gitlab.",
    "io.gitee.",
    "io.bitbucket.",
];

/// The `<scm>` repository of the latest release's POM. A bare artifact name is taken only for the
/// artifact whose group is that name or ends with it (`junit:junit`, `com.google.guava:guava`), as
/// many unrelated groups publish an artifact of a popular name; a group anyone can claim
/// ([`SELF_SERVICE_GROUPS`]) only when no other group has it.
async fn maven(name: &str) -> laravel::Result<Option<Found>> {
    let Some(url) = maven_url(name) else {
        return Ok(None);
    };
    let max_bytes = Registry::Maven.max_bytes();
    let Some(page) = net::fetch_optional(&url, max_bytes).await? else {
        return Ok(None);
    };
    let body = String::from_utf8_lossy(&page.body);
    let (group, artifact, version) = match name.split_once('/') {
        Some((group, artifact)) => {
            let version = element(&body, "release").or_else(|| element(&body, "latest"));
            (group.to_owned(), artifact.to_owned(), version.map(str::to_owned))
        }
        None => {
            let search: MavenSearch = serde_json::from_str(&body)?;
            fn group(doc: &MavenDoc) -> &str {
                doc.g.0.as_deref().unwrap_or_default()
            }
            let doc = search
                .response
                .docs
                .into_iter()
                .filter(|doc| {
                    let group = group(doc);
                    doc.a.0.as_deref() == Some(name) && (group == name || group.ends_with(&format!(".{name}")))
                })
                .min_by_key(|doc| SELF_SERVICE_GROUPS.iter().any(|prefix| group(doc).starts_with(prefix)));
            let Some(doc) = doc else {
                return Ok(None);
            };
            (
                doc.g.0.unwrap_or_default(),
                doc.a.0.unwrap_or_default(),
                doc.latest_version.0,
            )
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
    let Some(pom) = net::fetch_optional(&pom, max_bytes).await? else {
        return Ok(None);
    };
    // ponytail: text scan, not an XML parser; ceiling: an scm url that lives in a parent POM.
    let pom = String::from_utf8_lossy(&pom.body);
    Ok(Some(Found {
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

/// The PyPI project URL labels read, case aside: the repository's first, in order (tensorflow
/// names its repository only as `Download`).
const PROJECT_URL_LABELS: [&str; 8] = [
    "Source",
    "Source Code",
    "Repository",
    "Code",
    "GitHub",
    "Download",
    "Homepage",
    "Documentation",
];

#[derive(Deserialize)]
struct NpmLatest {
    #[serde(default)]
    repository: Text,
    #[serde(default)]
    homepage: Text,
}

#[derive(Deserialize)]
struct PyPi {
    info: PyPiInfo,
}

#[derive(Deserialize)]
struct PyPiInfo {
    #[serde(default)]
    home_page: Text,
    #[serde(default)]
    project_urls: Option<ProjectUrls>,
}

#[derive(Deserialize)]
struct Crates {
    #[serde(rename = "crate")]
    krate: Crate,
}

#[derive(Deserialize)]
struct Crate {
    #[serde(default)]
    repository: Text,
    #[serde(default)]
    homepage: Text,
}

/// The packages by name, each with its versions newest first.
#[derive(Deserialize)]
struct Packagist {
    packages: HashMap<String, First<PackagistVersion>>,
}

#[derive(Deserialize)]
struct PackagistVersion {
    #[serde(default)]
    source: Text,
    #[serde(default)]
    homepage: Text,
}

#[derive(Deserialize)]
struct RubyGem {
    #[serde(default)]
    source_code_uri: Text,
    #[serde(default)]
    homepage_uri: Text,
    #[serde(default)]
    bug_tracker_uri: Text,
}

#[derive(Deserialize)]
struct GoLatest {
    #[serde(rename = "Origin", default)]
    origin: Text,
}

#[derive(Deserialize)]
struct MavenSearch {
    response: MavenDocs,
}

#[derive(Deserialize)]
struct MavenDocs {
    docs: Vec<MavenDoc>,
}

#[derive(Deserialize)]
struct MavenDoc {
    #[serde(default)]
    g: Text,
    #[serde(default)]
    a: Text,
    #[serde(rename = "latestVersion", default)]
    latest_version: Text,
}

/// A string in package metadata, or an object's `url` (npm's `repository`, Packagist's `source`,
/// the Go proxy's `Origin`). Anything else is read past and kept as `None`, as an author can put
/// any JSON where a link belongs.
#[derive(Default)]
struct Text(Option<String>);

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TextVisitor)
    }
}

struct TextVisitor;

impl<'de> Visitor<'de> for TextVisitor {
    type Value = Text;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("any JSON value")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Text, E> {
        Ok(Text(Some(text.to_owned())))
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<Text, E> {
        Ok(Text(None))
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<Text, E> {
        Ok(Text(None))
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<Text, E> {
        Ok(Text(None))
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Text, E> {
        Ok(Text(None))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Text, E> {
        Ok(Text(None))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Text, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Text(None))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Text, A::Error> {
        let mut url = Text(None);
        while let Some(key) = map.next_key::<String>()? {
            match key.eq_ignore_ascii_case("url") {
                true => url = map.next_value()?,
                false => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(url)
    }
}

/// PyPI's `project_urls` under the [`PROJECT_URL_LABELS`], the first of each, so a map of any
/// size keeps at most seven.
#[derive(Default)]
struct ProjectUrls(Vec<(String, String)>);

impl<'de> Deserialize<'de> for ProjectUrls {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(ProjectUrlsVisitor)
    }
}

struct ProjectUrlsVisitor;

impl<'de> Visitor<'de> for ProjectUrlsVisitor {
    type Value = ProjectUrls;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a map of labels to URLs")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ProjectUrls, A::Error> {
        let mut urls: Vec<(String, String)> = Vec::new();
        while let Some(label) = map.next_key::<String>()? {
            let same = |known: &str| known.eq_ignore_ascii_case(&label);
            if PROJECT_URL_LABELS.iter().any(|known| same(known)) && !urls.iter().any(|(known, _)| same(known)) {
                if let Text(Some(url)) = map.next_value()? {
                    urls.push((label, url));
                }
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(ProjectUrls(urls))
    }
}

/// A list's first element, the rest read past.
struct First<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for First<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(FirstVisitor(PhantomData))
    }
}

struct FirstVisitor<T>(PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for FirstVisitor<T> {
    type Value = First<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a list")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<First<T>, A::Error> {
        let first = seq.next_element()?;
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(First(first))
    }
}
