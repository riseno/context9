//! The owner's `context9.json` (or `context7.json`) and the file filter it describes. Every field
//! is untrusted: a bad file or field gives a warning, never a failed run.

use std::path::Path;

use context9_parser::Format;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use laravel::http::client::reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::ingest::doc_folders::{self, VersionedFolder};
use crate::ingest::{files, select};

/// Read in this order; the first that exists wins.
pub const FILES: [&str; 2] = ["context9.json", "context7.json"];
const MAX_BYTES: u64 = 64 * 1024;
const MAX_ENTRIES: usize = 200;
const MAX_CHARS: usize = 500;
/// Directories never indexed, at any depth.
const DEFAULT_EXCLUDES: [&str; 7] = [
    ".git",
    "node_modules",
    "vendor",
    "target",
    "dist",
    ".github",
    "__pycache__",
];

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RepoConfig {
    pub project_title: Option<String>,
    pub description: Option<String>,
    pub branch: Option<String>,
    pub folders: Vec<String>,
    pub exclude_folders: Vec<String>,
    pub exclude_files: Vec<String>,
    pub rules: Vec<String>,
    pub previous_versions: Vec<PreviousVersion>,
    pub disallow: bool,
    pub redirect: Option<String>,
    /// The project's documentation site, as [`docs_url`] accepts it.
    pub docs_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviousVersion {
    pub tag: String,
    pub title: Option<String>,
}

/// `context9.json` if the tree has one, else `context7.json`, read with a 64 KB cap; the default
/// when there is neither. `None` with a warning when that file is unusable: `left_out` of the
/// checkout (a symlink, or over the size cap), unreadable, over 64 KB, or not a JSON object.
pub fn load(dir: &Path, left_out: &[String]) -> (Option<RepoConfig>, Vec<String>) {
    let left_out = |name: &str| left_out.iter().any(|path| path == name);
    let Some(name) = FILES
        .into_iter()
        .find(|name| left_out(name) || dir.join(name).symlink_metadata().is_ok())
    else {
        return (Some(RepoConfig::default()), Vec::new());
    };
    let ignored = |problem: &str| (None, vec![format!("{name} {problem}; ignored")]);
    if left_out(name) {
        return ignored("is not a regular file within the size cap");
    }
    let bytes = match files::read_bounded(&dir.join(name), MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::FileTooLarge => return ignored("is larger than 64 KB"),
        Err(_) => return ignored("could not be read"),
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(fields)) => {
            let (config, warnings) = parse(name, &fields);
            (Some(config), warnings)
        }
        Ok(_) => ignored("is not a JSON object"),
        Err(_) => ignored("is not valid JSON"),
    }
}

fn parse(name: &str, object: &Map<String, Value>) -> (RepoConfig, Vec<String>) {
    let mut config = RepoConfig::default();
    let mut w = Fields {
        name,
        warnings: Vec::new(),
    };
    for (key, value) in object {
        match key.as_str() {
            "projectTitle" => config.project_title = w.string(key, value),
            "description" => config.description = w.string(key, value),
            "branch" => config.branch = w.string(key, value),
            "redirect" => config.redirect = w.string(key, value),
            "folders" => config.folders = w.strings(key, value),
            "excludeFolders" => config.exclude_folders = w.strings(key, value),
            "excludeFiles" => config.exclude_files = w.strings(key, value),
            "rules" => config.rules = w.strings(key, value),
            "previousVersions" => config.previous_versions = w.previous_versions(value),
            // Not `Fields::string`: a URL cut to fit would name another page.
            "docsUrl" => match value.as_str().and_then(docs_url) {
                Some(url) => config.docs_url = Some(url.into()),
                None => w.warn("`docsUrl` must be an https URL of at most 500 characters; ignored".to_owned()),
            },
            "disallow" => match value {
                Value::Bool(disallow) => config.disallow = *disallow,
                _ => w.warn("`disallow` must be true or false; ignored".to_owned()),
            },
            // Written by the hosted service for claiming a library; nothing to apply here.
            "$schema" | "url" | "public_key" => {}
            unknown => w.warn(format!("unknown field `{}` ignored", printable(unknown))),
        }
    }
    (config, w.warnings)
}

struct Fields<'a> {
    name: &'a str,
    warnings: Vec<String>,
}

impl Fields<'_> {
    fn warn(&mut self, warning: String) {
        // A file of thousands of bad keys stays a short list.
        match self.warnings.len() {
            ..20 => self.warnings.push(warning),
            20 => self.warnings.push(format!("more problems in {} not shown", self.name)),
            _ => {}
        }
    }

    fn string(&mut self, key: &str, value: &Value) -> Option<String> {
        match value {
            Value::String(text) => Some(self.cut(key, text)),
            _ => {
                self.warn(format!("`{key}` must be a string; ignored"));
                None
            }
        }
    }

    fn strings(&mut self, key: &str, value: &Value) -> Vec<String> {
        let Some(items) = value.as_array().filter(|items| items.iter().all(Value::is_string)) else {
            self.warn(format!("`{key}` must be a list of strings; ignored"));
            return Vec::new();
        };
        if items.len() > MAX_ENTRIES {
            self.warn(format!(
                "`{key}` has more than {MAX_ENTRIES} entries; the rest are ignored"
            ));
        }
        items
            .iter()
            .take(MAX_ENTRIES)
            .filter_map(Value::as_str)
            .map(|text| self.cut(key, text))
            .collect()
    }

    fn previous_versions(&mut self, value: &Value) -> Vec<PreviousVersion> {
        let items = value.as_array().map_or(&[][..], Vec::as_slice);
        let versions: Vec<PreviousVersion> = items
            .iter()
            .take(MAX_ENTRIES)
            .filter_map(|item| {
                Some(PreviousVersion {
                    tag: item.get("tag")?.as_str()?.chars().take(MAX_CHARS).collect(),
                    title: item
                        .get("title")
                        .and_then(Value::as_str)
                        .map(|title| title.chars().take(MAX_CHARS).collect()),
                })
            })
            .collect();
        if !value.is_array() || versions.len() < items.len().min(MAX_ENTRIES) {
            self.warn("`previousVersions` entries need a `tag` string; the others are ignored".to_owned());
        }
        versions
    }

    fn cut(&mut self, key: &str, text: &str) -> String {
        if text.chars().count() > MAX_CHARS {
            self.warn(format!("`{key}` is cut to {MAX_CHARS} characters"));
        }
        text.chars().take(MAX_CHARS).collect()
    }
}

/// The documentation site `raw` names: `https`, a host name rather than an IP address and without
/// a trailing dot, the default port, no credentials or fragment, at most 500 characters. A crawl
/// stays in the URL's directory, so a last path segment without a file extension gets a `/`.
pub fn docs_url(raw: &str) -> Option<Url> {
    let mut url = Url::parse(raw).ok()?;
    let last = url.path().rsplit('/').next().unwrap_or_default();
    // An extension starts with a letter, so a version such as `1.2.3` names a directory.
    let file = last
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.starts_with(|c: char| c.is_ascii_alphabetic()));
    if !last.is_empty() && !file {
        url.set_path(&format!("{}/", url.path()));
    }
    let plain = url.scheme() == "https"
        && url.domain().is_some_and(|host| !host.ends_with('.'))
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && url.as_str().chars().count() <= MAX_CHARS;
    plain.then_some(url)
}

/// At most 20 rules, each trimmed, without control characters, at most 500 characters; empty
/// rules are dropped. Rules reach agents, so they are screened here before they are stored.
pub fn screen_rules(rules: Vec<String>) -> Vec<String> {
    rules
        .into_iter()
        .map(|rule| {
            let clean: String = rule.chars().filter(|c| !c.is_control()).collect();
            clean.trim().chars().take(MAX_CHARS).collect::<String>()
        })
        .filter(|rule| !rule.is_empty())
        .take(20)
        .collect()
}

/// A field name fit for a warning: at most 40 of its letters, digits and `_-$.`.
fn printable(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '$' | '.'))
        .take(40)
        .collect()
}

/// Which files of a repository to index, from `folders`, `excludeFolders`, `excludeFiles` and the
/// default excludes. Paths are relative to the repository root and `/`-separated.
pub struct DocFilter {
    /// `None` indexes the whole repository.
    include: Option<GlobSet>,
    /// The `folders` entries that themselves name a translation (`docs/ja`), and what is under them.
    translations: GlobSet,
    exclude: GlobSet,
    exclude_files: GlobSet,
    left_out: Vec<VersionedFolder>,
    only: Option<String>,
}

impl DocFilter {
    pub fn new(config: &RepoConfig) -> (DocFilter, Vec<String>) {
        let mut warnings = Vec::new();
        // With every `folders` pattern invalid, the whole repository is indexed, as with none.
        let include = Some(folder_set("folders", &config.folders, &mut warnings)).filter(|set| !set.is_empty());
        let translations: Vec<String> = config
            .folders
            .iter()
            .map(|folder| trim(folder).to_owned())
            // As a file (`README.ja.md`) or as a directory.
            .filter(|folder| select::is_translation_path(folder) || select::is_translation_path(&format!("{folder}/")))
            .collect();
        let filter = DocFilter {
            include,
            translations: folder_set("folders", &translations, &mut Vec::new()),
            exclude: folder_set("excludeFolders", &config.exclude_folders, &mut warnings),
            exclude_files: glob_set(
                "excludeFiles",
                config.exclude_files.iter().map(|glob| trim(glob)),
                &mut warnings,
            ),
            left_out: Vec::new(),
            only: None,
        };
        (filter, warnings)
    }

    /// Leaves out the folders that are versions of their own.
    pub fn leave_out(&mut self, folders: &[VersionedFolder]) {
        self.left_out = folders.to_vec();
    }

    /// Narrows to one folder's files, for the version it is.
    pub fn keep_only(&mut self, folder: &str) {
        self.only = Some(folder.to_owned());
    }

    /// Whether a `folders` entry names `path` or a directory above it.
    pub fn lists(&self, path: &str) -> bool {
        self.include.as_ref().is_some_and(|include| include.is_match(path))
    }

    /// Whether a `folders` entry that names a translation covers `path`; a parent such as `docs`
    /// does not count.
    pub fn lists_translation(&self, path: &str) -> bool {
        self.translations.is_match(path)
    }

    /// Excludes always win over `folders`. HTML is usually a repository's build output, so it is
    /// indexed only under a `folders` entry.
    pub fn allows(&self, path: &str) -> bool {
        let name = path.rsplit('/').next().unwrap_or(path);
        if path.split('/').any(|part| DEFAULT_EXCLUDES.contains(&part))
            || self.exclude.is_match(path)
            || self.exclude_files.is_match(path)
            || self.exclude_files.is_match(name)
            || doc_folders::in_folder(path, &self.left_out)
            || self
                .only
                .as_ref()
                .is_some_and(|folder| !doc_folders::under(path, folder))
        {
            return false;
        }
        match &self.include {
            Some(include) => include.is_match(path),
            None => Format::from_path(path) != Some(Format::Html),
        }
    }
}

/// A folder entry matches the folder and everything under it.
fn folder_set(key: &str, folders: &[String], warnings: &mut Vec<String>) -> GlobSet {
    let globs = folders.iter().flat_map(|folder| match trim(folder) {
        "" => vec!["**".to_owned()],
        folder => vec![folder.to_owned(), format!("{folder}/**")],
    });
    glob_set(key, globs, warnings)
}

fn glob_set(key: &str, globs: impl IntoIterator<Item = impl AsRef<str>>, warnings: &mut Vec<String>) -> GlobSet {
    let mut set = GlobSetBuilder::new();
    let mut invalid = 0;
    for glob in globs {
        match GlobBuilder::new(glob.as_ref()).literal_separator(true).build() {
            Ok(glob) => {
                set.add(glob);
            }
            Err(_) => invalid += 1,
        }
    }
    if invalid > 0 {
        warnings.push(format!("`{key}` has {invalid} invalid pattern(s); they are skipped"));
    }
    set.build().unwrap_or_else(|_| {
        warnings.push(format!("`{key}` patterns are too complex; ignored"));
        GlobSet::empty()
    })
}

fn trim(glob: &str) -> &str {
    glob.trim()
        .trim_start_matches("./")
        .trim_start_matches('/')
        .trim_end_matches('/')
}
