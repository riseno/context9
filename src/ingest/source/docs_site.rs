//! A repository's documentation site, indexed beside its own docs when those are thin.

use std::collections::HashSet;
use std::sync::LazyLock;

use laravel::http::client::reqwest::Url;
use regex::Regex;

use crate::config::ingest::Ingest;
use crate::ingest::git::{self, Checkout};
use crate::ingest::register;
use crate::ingest::repo_config::{self, RepoConfig};
use crate::ingest::source::DocFile;
use crate::ingest::source::pages::Budget;
use crate::ingest::source::website;
use crate::models::{Library, LibraryOrigin, LibraryVersion};

/// Whether the docs in `files`, the READMEs, licences, changelogs and examples aside, are fewer
/// than `DOCS_SITE_THIN_FILES` or smaller than `DOCS_SITE_THIN_BYTES`.
pub fn is_thin(files: &[DocFile], config: &Ingest) -> bool {
    let docs = files
        .iter()
        .filter(|file| !is_boilerplate(&file.path) && !git::is_example(&file.path));
    let (count, bytes) = docs.fold((0, 0), |(count, bytes), file| (count + 1, bytes + file.bytes));
    count < config.docs_site_thin_files || bytes < config.docs_site_thin_bytes
}

/// The file names `count_docs` of `scripts/seed-candidates.py` leaves out, by the same pattern:
/// READMEs, changelogs, and licence texts (`LICENSE-MIT`, not a guide such as `license-keys.md`).
static BOILERPLATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^((readme|changelog)([-_.].*)?|(changes|history)(\.\w+)?|((mit|apache|bsd|isc|mpl|gpl|lgpl|agpl|bsl|boost|unlicense|cc0)[-_])?(license|licence|copying)([-_.](mit|apache|bsd|isc|mpl|gpl|lgpl|agpl|bsl|boost|unlicense|cc0|lesser|[0-9]+|md|markdown|txt|rst))*)$",
    )
    .expect("the pattern compiles")
});

/// A README, licence or changelog, wherever it is.
fn is_boilerplate(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    folders
        .split('/')
        .any(|folder| matches!(folder, "changelog" | "changelog.d" | "relnotes"))
        || BOILERPLATE.is_match(name)
}

/// The site the owner declares: `context9.json` `docsUrl`, else the library's `docs_url`, as
/// [`repo_config::docs_url`] accepts it. A switched-on library gets only its `docs_url`, the one
/// its licence note was recorded against.
pub fn site_url(library: &Library, config: Option<&RepoConfig>) -> Option<Url> {
    let declared = config
        .filter(|_| !library.docs_site_enabled)
        .and_then(|config| config.docs_url.as_deref())
        .or(library.docs_url.as_deref())?;
    repo_config::docs_url(declared)
}

/// Adds the site's pages to `files` as `site/<url path>.html`, for the default version of a
/// library the operator added whose docs are thin. A site that cannot be crawled is a warning.
/// `attached` keeps the pages on disk. Returns the warnings.
// ponytail: the site is read only when a run is, so a changed page waits for the repository's next
// commit or `library:reindex`.
pub async fn supplement(
    library: &Library,
    version: &LibraryVersion,
    files: &mut Vec<DocFile>,
    config: Option<&RepoConfig>,
    attached: &mut Vec<Checkout>,
) -> Vec<String> {
    let ingest = Ingest::for_library(library);
    let max_pages = match ingest.docs_site_max_pages {
        0 if library.docs_site_enabled => ingest.docs_site_library_pages,
        pages => pages,
    };
    // A site's licence is not checked, so only what the operator added gets one (risk R7).
    if library.origin != LibraryOrigin::Operator
        || !version.is_default
        || version.docs_folder.is_some()
        || max_pages == 0
        || !is_thin(files, &ingest)
    {
        return Vec::new();
    }
    // The run ends on either (`disallow`, or a `redirect` elsewhere), so nothing is asked of the site.
    let withdrawn = config.is_some_and(|config| {
        config.disallow
            || config
                .redirect
                .as_deref()
                .and_then(|target| register::normalize_slug(target).ok())
                .is_some_and(|target| target != library.slug)
    });
    if withdrawn {
        return Vec::new();
    }
    let Some(url) = site_url(library, config) else {
        return Vec::new();
    };
    let mut budget = Budget::for_library(library);
    // The sitemap is one request more than the pages. The pages are not cut to the files left
    // under `INGEST_MAX_FILES`: a run over it fails, as any run.
    budget.max_pages = max_pages + 1;
    // A site too big for the bytes left is cut, so it never costs the repository its docs.
    budget.max_bytes = budget
        .max_bytes
        .saturating_sub(files.iter().map(|file| file.bytes).sum());
    let site = match website::crawl(&url, budget, &ingest).await {
        Ok(site) => site,
        Err(error) => return vec![format!("docs site {url} was not indexed: {error}")],
    };
    let mut paths = HashSet::new();
    for mut file in site.files {
        let Some(page) = file.url.as_deref().and_then(|page| Url::parse(page).ok()) else {
            continue;
        };
        file.path = site_path(&page);
        if paths.insert(file.path.clone()) {
            files.push(file);
        }
    }
    attached.push(site.checkout);
    site.warnings
        .iter()
        .map(|warning| format!("docs site {url}: {warning}"))
        .collect()
}

fn site_path(url: &Url) -> String {
    let page = url.path().trim_matches('/');
    let page = page.strip_suffix(".html").unwrap_or(page);
    let page = if page.is_empty() { "index" } else { page };
    match url.query() {
        Some(query) => format!("site/{page}?{query}.html"),
        None => format!("site/{page}.html"),
    }
}
