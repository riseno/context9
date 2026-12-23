//! Adding a library: its slug, its row and its default version.

use context9_core::LibraryId;
use laravel::http::client::reqwest::Url;
use laravel::model::create;
use laravel::workflow::Started;

use crate::models::{Library, LibraryKind, LibraryVersion};

#[derive(Debug, thiserror::Error)]
pub enum RegisterError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0} is already added")]
    Exists(String),
    #[error("{0}")]
    Other(laravel::Error),
}

// `laravel::Error` isn't a `std::error::Error`, so thiserror's `#[from]` can't take it.
impl From<laravel::Error> for RegisterError {
    fn from(error: laravel::Error) -> Self {
        RegisterError::Other(error)
    }
}

pub struct Registered {
    pub library: Library,
    pub version: LibraryVersion,
}

/// Creates the library (queued) and its default version `latest`. `target` is `owner/name` or an
/// https repository URL for `Git`, and an https URL for the other kinds; `git_ref` and
/// `clone_url` apply to `Git` only.
pub async fn register(
    kind: LibraryKind,
    target: &str,
    git_ref: Option<&str>,
    clone_url: Option<&str>,
) -> Result<Registered, RegisterError> {
    if kind != LibraryKind::Git && (git_ref.is_some() || clone_url.is_some()) {
        return Err(RegisterError::Invalid(
            "a ref and a clone URL apply to git libraries only".to_owned(),
        ));
    }
    let slug = slug_for(kind, target)?;
    let (title, repo_url) = match kind {
        LibraryKind::Git => {
            let (_, name, url) = parse_repo(target)?;
            (name, clone_url.map_or(url, str::to_owned))
        }
        _ => (
            https_url(target)?.host_str().unwrap_or_default().to_owned(),
            target.to_owned(),
        ),
    };
    if let Some(existing) = Library::first_where(Library::slug.eq(&slug)).await? {
        return Err(match existing.repo_url == repo_url {
            true => RegisterError::Exists(slug),
            false => RegisterError::Invalid(format!("slug {slug} is taken by {}", existing.repo_url)),
        });
    }
    let library = create!(Library {
        slug: &slug,
        kind,
        title,
        description: "",
        repo_url,
    })
    .await?;
    let version = create!(LibraryVersion {
        library: &library,
        label: "latest",
        git_ref: git_ref.map(str::to_owned),
        is_default: true,
    })
    .await?;
    Ok(Registered { library, version })
}

/// Git: `/{owner}/{name}`. Otherwise a prefix for the kind and the URL's host and path, without a
/// trailing `/llms.txt`, as lowercase letters, digits, dots and single dashes, at most 100 long.
pub fn slug_for(kind: LibraryKind, target: &str) -> Result<String, RegisterError> {
    let prefix = match kind {
        LibraryKind::Git => return Ok(parse_repo(target)?.0),
        LibraryKind::Llmstxt => "llmstxt",
        LibraryKind::Openapi => "openapi",
        LibraryKind::Website => "websites",
    };
    let url = https_url(target)?;
    let place = format!("{}{}", url.host_str().unwrap_or_default(), url.path()).to_lowercase();
    let place = place.strip_suffix("/llms.txt").unwrap_or(&place);
    let mut name = String::new();
    for c in place.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(100);
    Ok(format!("/{prefix}/{}", name.trim_end_matches('-')))
}

/// `/Owner/Name`, `Owner/Name` and `owner/name` all give `/owner/name`.
pub fn normalize_slug(input: &str) -> Result<String, RegisterError> {
    let invalid = || RegisterError::Invalid(format!("expected a library ID like /owner/name, got `{input}`"));
    let id: LibraryId = format!("/{}", input.trim_start_matches('/'))
        .parse()
        .map_err(|_| invalid())?;
    match id.version {
        None => Ok(id.slug()),
        Some(_) => Err(invalid()),
    }
}

/// An error when `sync` asked to index in this process but a run for the version is already going.
pub fn ensure_started(started: Started, sync: bool) -> laravel::Result<()> {
    match started {
        Started::Existing(_) if sync => Err(laravel::Error::msg(
            "an indexing run for this library is already in progress",
        )),
        _ => Ok(()),
    }
}

/// The library ID, display name and clone URL for `owner/name` or an https repository URL.
fn parse_repo(repo: &str) -> Result<(String, String, String), RegisterError> {
    let (host, path) = match repo.strip_prefix("https://") {
        Some(rest) => rest.split_once('/').unwrap_or((rest, "")),
        None => ("github.com", repo),
    };
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match path.split('/').collect::<Vec<_>>().as_slice() {
        [owner, name] if valid(owner) && valid(name) && !host.is_empty() => Ok((
            format!("/{owner}/{name}").to_lowercase(),
            (*name).to_owned(),
            format!("https://{host}/{owner}/{name}"),
        )),
        _ => Err(RegisterError::Invalid(format!(
            "expected `owner/name` or https://host/owner/name, got `{repo}`"
        ))),
    }
}

fn https_url(target: &str) -> Result<Url, RegisterError> {
    match Url::parse(target) {
        Ok(url) if url.scheme() == "https" && url.host_str().is_some_and(|host| !host.is_empty()) => Ok(url),
        _ => Err(RegisterError::Invalid(format!(
            "expected an https:// URL, got `{target}`"
        ))),
    }
}
