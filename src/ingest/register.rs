//! Adding a library: its slug, its row and its default version.

use context9_core::LibraryId;
use laravel::db;
use laravel::http::client::reqwest::Url;
use laravel::model::create;
use laravel::workflow::Started;

use crate::ingest::host::Host;
use crate::ingest::versions;
use crate::models::{FoundVia, Library, LibraryKind, LibraryOrigin, LibraryVersion, VersionSource};

/// The longest text a `string` column holds, as a slug or a clone URL.
pub(crate) const MAX_COLUMN_CHARS: usize = 255;
/// The first part of the IDs of libraries that are not git repositories. A GitHub owner of one of
/// these names gets a host-qualified ID, so the two kinds never share an ID.
pub const NON_GIT_PREFIXES: [&str; 3] = ["llmstxt", "openapi", "websites"];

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

/// What the operator knows of a library and its repository does not say.
#[derive(Debug, Default)]
pub struct Named {
    /// Instead of the repository's (or the host's) name.
    pub title: Option<String>,
    pub docs_url: Option<String>,
}

pub struct Registered {
    pub library: Library,
    pub version: LibraryVersion,
}

/// A git repository named by `owner/name` on GitHub or by an https URL.
pub struct Repo {
    /// `/owner/name` on GitHub; elsewhere, and on GitHub for an owner named like one of the
    /// [`NON_GIT_PREFIXES`], `/{host}/{owner}~{name}`, so no host can take a GitHub repository's
    /// ID. Lowercase.
    pub slug: String,
    pub name: String,
    /// The https URL to clone, built from the parsed host and path.
    pub url: String,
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
    register_named(kind, target, git_ref, clone_url, Named::default()).await
}

/// [`register`] with what the operator names, written with the library, so that a failure leaves
/// no half of it.
pub async fn register_named(
    kind: LibraryKind,
    target: &str,
    git_ref: Option<&str>,
    clone_url: Option<&str>,
    named: Named,
) -> Result<Registered, RegisterError> {
    register_from(
        LibraryOrigin::Operator,
        FoundVia::Operator,
        kind,
        target,
        git_ref,
        clone_url,
        named,
    )
    .await
}

/// [`register`] for a library an agent asked for that nobody had added, found as `found_via` says.
pub async fn register_on_demand(
    kind: LibraryKind,
    target: &str,
    found_via: FoundVia,
) -> Result<Registered, RegisterError> {
    register_from(
        LibraryOrigin::OnDemand,
        found_via,
        kind,
        target,
        None,
        None,
        Named::default(),
    )
    .await
}

async fn register_from(
    origin: LibraryOrigin,
    found_via: FoundVia,
    kind: LibraryKind,
    target: &str,
    git_ref: Option<&str>,
    clone_url: Option<&str>,
    named: Named,
) -> Result<Registered, RegisterError> {
    if kind != LibraryKind::Git && (git_ref.is_some() || clone_url.is_some()) {
        return Err(RegisterError::Invalid(
            "a ref and a clone URL apply to git libraries only".to_owned(),
        ));
    }
    if git_ref.is_some_and(|name| !versions::is_ref_name(name)) {
        return Err(RegisterError::Invalid(
            "the ref must be a branch or tag name".to_owned(),
        ));
    }
    let slug = slug_for(kind, target)?;
    let (title, repo_url) = match kind {
        LibraryKind::Git => {
            let repo = parse_repo(target)?;
            (repo.name, clone_url.map_or(repo.url, str::to_owned))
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
    let registered = db::transaction(async |_| {
        let library = create!(Library {
            slug: &slug,
            kind,
            title: named.title.clone().unwrap_or_else(|| title.clone()),
            description: "",
            repo_url: repo_url.clone(),
            docs_url: named.docs_url.clone(),
            origin,
            found_via,
        })
        .await?;
        let version = create!(LibraryVersion {
            library: &library,
            label: "latest",
            git_ref: git_ref.map(str::to_owned),
            is_default: true,
            source: VersionSource::Default,
        })
        .await?;
        Ok(Registered { library, version })
    })
    .await?;
    Ok(registered)
}

/// Git: [`Repo::slug`]. Otherwise a prefix for the kind and the URL's host and path, without a
/// trailing `/llms.txt`, as lowercase letters, digits, dots and single dashes, at most 100 long.
pub fn slug_for(kind: LibraryKind, target: &str) -> Result<String, RegisterError> {
    let [llmstxt, openapi, websites] = NON_GIT_PREFIXES;
    let prefix = match kind {
        LibraryKind::Git => return Ok(parse_repo(target)?.slug),
        LibraryKind::Llmstxt => llmstxt,
        LibraryKind::Openapi => openapi,
        LibraryKind::Website => websites,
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
        None if id.slug().len() <= MAX_COLUMN_CHARS => Ok(id.slug()),
        _ => Err(invalid()),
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

/// `owner/name` (on GitHub) or `https://host/owner/name`, parsed once: the clone URL is built from
/// the parsed host and path, so git connects to the host that was checked. User info, a query, a
/// fragment and `\`, which git and WHATWG read differently, are refused.
pub fn parse_repo(repo: &str) -> Result<Repo, RegisterError> {
    let invalid = || {
        RegisterError::Invalid(format!(
            "expected `owner/name` or https://host/owner/name, got `{repo}`"
        ))
    };
    let url = match repo.starts_with("https://") {
        true => repo.to_owned(),
        false => format!("https://github.com/{repo}"),
    };
    let url = Url::parse(&url).map_err(|_| invalid())?;
    if repo.contains('\\')
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    let host = url.host_str().ok_or_else(invalid)?;
    let path = url.path().trim_matches('/').trim_end_matches(".git");
    let valid = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    let [owner, name] = path.split('/').collect::<Vec<_>>()[..] else {
        return Err(invalid());
    };
    if !valid(owner) || !valid(name) {
        return Err(invalid());
    }
    let authority = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    let clone_url = format!("https://{authority}/{owner}/{name}");
    if clone_url.len() > MAX_COLUMN_CHARS {
        return Err(invalid());
    }
    let reserved = NON_GIT_PREFIXES.contains(&owner.to_lowercase().as_str());
    let slug = match Host::from_url(&clone_url) {
        Host::GitHub if !reserved => format!("/{owner}/{name}"),
        _ => format!(
            "/{}/{owner}~{name}",
            authority.strip_prefix("www.").unwrap_or(&authority)
        ),
    };
    Ok(Repo {
        slug: slug.to_lowercase(),
        name: name.to_owned(),
        url: clone_url,
    })
}

fn https_url(target: &str) -> Result<Url, RegisterError> {
    match Url::parse(target) {
        Ok(url) if url.scheme() == "https" && url.host_str().is_some_and(|host| !host.is_empty()) => Ok(url),
        _ => Err(RegisterError::Invalid(format!(
            "expected an https:// URL, got `{target}`"
        ))),
    }
}
