//! Fetches a repository ref into a scratch directory without trusting its content.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use context9_parser::{Format, ParseOptions, SnippetKind, example_language, parse_markdown};
use laravel::http::client::reqwest::Url;
use laravel::process::{OutputKind, Process, ProcessFailed};
use laravel::stream::StreamExt;
use laravel::task;
use laravel::time::ToSpan;
use sha2::{Digest, Sha256};

use crate::config::ingest::Ingest;
use crate::ingest::doc_folders::VersionedFolder;
use crate::ingest::repo_config::{self, DocFilter, RepoConfig};
use crate::ingest::select::{self, Class};
use crate::ingest::source::{DocFile, Fetch, docs_site};
use crate::ingest::{doc_folders, files, includes, license, net, versions};
use crate::models::{Library, LibraryVersion};

/// A shallow clone that is deleted when dropped.
#[derive(Debug)]
pub struct Checkout {
    pub dir: PathBuf,
    pub commit_sha: String,
    /// [`docs_oid`] of a repository's version; `None` for other sources.
    pub docs_oid: Option<String>,
    pub ref_name: String,
    /// The owner config files the checkout left out: symlinks, or over the size cap.
    pub left_out_config: Vec<String>,
    /// Only the root README and examples were checked out, as the repository has no other docs.
    pub fallback: bool,
    /// The directories whose `.txt` files are reStructuredText (`""`: the whole tree).
    pub rst_text_roots: Vec<String>,
    /// Every documentation file checked out, before versioned folders are told apart.
    pub doc_paths: Vec<String>,
    /// The default version's versioned doc folders, which its files leave out.
    pub versioned_folders: Vec<VersionedFolder>,
    /// What the checkout skipped, for the run's warnings.
    pub warnings: Vec<String>,
    /// How many files of each [`UNREAD`] format the checkout passed over, by extension.
    pub skipped_formats: BTreeMap<String, u64>,
}

/// A remote git is allowed to contact: the https URL as [`net::check_url`] parsed it, plus the
/// addresses it checked, which git must use instead of resolving the host again.
#[derive(Debug, Clone)]
pub struct Remote {
    pub url: String,
    /// `host:port:address[,address]` for `http.curloptResolve`; `None` for a local URL or an IP
    /// address, which git does not resolve.
    pub pin: Option<String>,
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Clones the version's ref and lists the documentation its config allows (the README and the
/// examples when that is all there is), with the config's title and description (else the
/// README's summary, when the library has no description yet) and the license.
pub async fn fetch_git(library: &Library, version: &LibraryVersion) -> laravel::Result<Fetch> {
    // A broken file on the default branch keeps the last good config, so a typo neither drops the
    // `previousVersions` versions nor lifts a `disallow`.
    let last_good: RepoConfig = version
        .is_default
        .then(|| library.config.clone())
        .flatten()
        .and_then(|stored| serde_json::from_value(stored).ok())
        .unwrap_or_default();
    let mut checkout = clone_docs(&library.repo_url, version.git_ref.as_deref(), &last_good).await?;
    // A docs folder removed upstream has no id, and reads as a checkout without documentation.
    checkout.docs_oid = docs_oid(&checkout.dir, version.docs_folder.as_deref()).await.ok();
    let (loaded, config_warnings) = repo_config::load(&checkout.dir, &checkout.left_out_config);
    let config = loaded.unwrap_or(last_good);
    let (mut filter, filter_warnings) = DocFilter::new(&config);
    let mut warnings = [checkout.warnings.clone(), config_warnings, filter_warnings].concat();
    if version.is_default
        && config
            .branch
            .as_ref()
            .is_some_and(|branch| *branch != checkout.ref_name)
    {
        warnings.push("`branch` is not applied; the default branch is indexed".to_owned());
    }
    let ingest = Ingest::for_library(library);
    match &version.docs_folder {
        Some(folder) => filter.keep_only(folder),
        None if version.is_default && ingest.versioned_folders => {
            checkout.versioned_folders = doc_folders::detect(&doc_dirs(&checkout, &filter));
            filter.leave_out(&checkout.versioned_folders);
        }
        None => {}
    }
    let mut found = doc_files(&checkout, &filter)?;
    if version.docs_folder.is_none() && found.iter().all(|file| is_root_readme(&file.path)) {
        found = check_out_fallback(&mut checkout, &filter).await?;
    }
    let (mut files, left_out) = select::select_files(found, &ingest);
    warnings.extend(left_out);
    let mut attached = Vec::new();
    warnings.extend(docs_site::supplement(library, version, &mut files, Some(&config), &mut attached).await);
    let readme = || match files.iter().find(|file| file.path.eq_ignore_ascii_case("README.md")) {
        Some(readme) if library.description.is_empty() => readme_summary(&readme.abs),
        _ => None,
    };
    Ok(Fetch {
        license: license::detect(&checkout.dir),
        title: config.project_title.clone(),
        description: config.description.clone().or_else(readme),
        config: Some(config),
        checkout,
        files,
        warnings,
        attached,
    })
}

pub(crate) const DOC_DIRECTORIES: [&str; 7] = ["docs", "doc", "documentation", "website", "site", "guide", "guides"];

/// The documentation tree's id, from the root tree's id and its `(name, type, oid)` entries, as
/// `git ls-tree` and GitHub's GraphQL list them. Without a documentation directory the docs may
/// sit anywhere, so it is the root tree's id; with one, a digest of the documentation entries, the
/// licence and the repository configuration, so a commit to the code alone leaves it unchanged.
pub fn docs_digest<'a>(root_oid: &str, entries: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>) -> String {
    let (mut docs, mut has_directory) = (Vec::new(), false);
    for (name, kind, oid) in entries {
        let is_doc = match kind {
            "tree" => {
                let directory = DOC_DIRECTORIES.iter().any(|known| name.eq_ignore_ascii_case(known));
                has_directory |= directory;
                directory
            }
            "blob" => {
                // Any `.txt` may be reStructuredText, bar those that never are documentation.
                Format::from_path_in(name, &[String::new()]).is_some()
                    || is_root_readme(name)
                    || repo_config::FILES.contains(&name)
                    || license::is_file(name)
            }
            _ => false,
        };
        if is_doc {
            docs.push(format!("{name}\0{kind}\0{oid}\n"));
        }
    }
    if !has_directory {
        return root_oid.to_owned();
    }
    docs.sort_unstable();
    hex::encode(Sha256::digest(docs.concat()))
}

/// The id of the checkout's documentation: `docs_folder`'s tree, else [`docs_digest`] of the root.
pub async fn docs_oid(checkout: &Path, docs_folder: Option<&str>) -> laravel::Result<String> {
    let config = Ingest::current();
    let dir = checkout.to_string_lossy();
    let object = match docs_folder {
        Some(folder) => format!("HEAD:{folder}"),
        None => "HEAD^{tree}".to_owned(),
    };
    let oid = run_git(&config, vec!["-C", &dir, "rev-parse", &object]).await?;
    let oid = oid.trim();
    if docs_folder.is_some() {
        return Ok(oid.to_owned());
    }
    let tree = run_git(&config, vec!["-C", &dir, "ls-tree", "-z", "HEAD"]).await?;
    let entries = tree.split('\0').filter_map(|entry| {
        let (meta, name) = entry.split_once('\t')?;
        let mut meta = meta.split(' ').skip(1);
        Some((name, meta.next()?, meta.next()?))
    });
    Ok(docs_digest(oid, entries))
}

/// The commit `git_ref` names exactly (a branch, else a tag; `None` for the default branch) and
/// the ref's name. A tag names the commit it points at, not the tag object.
pub async fn resolve_ref(url: &str, git_ref: Option<&str>) -> laravel::Result<(String, String)> {
    let config = Ingest::current();
    let remote = remote(url, &config).await?;
    let url = remote.url.as_str();
    // In order of preference.
    let wanted: Vec<String> = match git_ref {
        Some(name) => vec![
            format!("refs/heads/{name}"),
            format!("refs/tags/{name}^{{}}"),
            format!("refs/tags/{name}"),
        ],
        None => vec!["HEAD".to_owned()],
    };
    let mut args = vec!["ls-remote", "--symref", "--", url];
    args.extend(wanted.iter().map(String::as_str));
    let output = run_git_remote(&config, &remote, args).await?;

    let mut name = git_ref.map(str::to_owned);
    let mut best: Option<(usize, &str)> = None;
    for line in output.lines() {
        if let Some(symref) = line.strip_prefix("ref: refs/heads/") {
            name.get_or_insert_with(|| symref.split('\t').next().unwrap_or_default().to_owned());
        } else if let Some((hash, reference)) = line.split_once('\t')
            && let Some(rank) = wanted.iter().position(|wanted| wanted == reference)
            && best.is_none_or(|(best, _)| rank < best)
        {
            best = Some((rank, hash));
        }
    }
    match (best, name) {
        (Some((_, sha)), Some(name)) => Ok((sha.to_owned(), name)),
        _ => Err(laravel::Error::msg(format!(
            "ref `{}` not found in {url}",
            git_ref.unwrap_or("HEAD")
        ))),
    }
}

/// Tags with more than this are listed in part.
const MAX_TAGS: usize = 5000;
/// Git is stopped once the tag list it prints passes this, as a remote may advertise any number.
pub const MAX_TAG_LIST_BYTES: usize = 1024 * 1024;

/// The repository's tag names, at most 5000 from the first megabyte of the list, leaving out
/// names that are not [`versions::is_ref_name`].
pub async fn list_tags(url: &str) -> laravel::Result<Vec<String>> {
    let config = Ingest::current();
    let remote = remote(url, &config).await?;
    let args = vec!["ls-remote", "--tags", "--refs", "--", remote.url.as_str()];
    let mut git = git_remote(&config, &remote, args)?.quietly().start()?;
    let mut chunks = git.chunks();
    let mut output = Vec::new();
    while let Some(chunk) = chunks.next().await {
        if chunk.kind() == OutputKind::Stdout {
            output.extend_from_slice(chunk.bytes());
        }
        if output.len() > MAX_TAG_LIST_BYTES {
            break;
        }
    }
    // Unread chunks would pile up in memory while git stops.
    drop(chunks);
    match output.len() > MAX_TAG_LIST_BYTES {
        true => {
            git.stop(1.seconds()).await?;
            // The last line may be cut.
            output.truncate(output.iter().rposition(|byte| *byte == b'\n').unwrap_or(0));
        }
        false => {
            git.wait().await?.ensure_successful().map_err(failure)?;
        }
    }
    Ok(String::from_utf8_lossy(&output)
        .lines()
        .filter_map(|line| line.split_once('\t')?.1.strip_prefix("refs/tags/"))
        .filter(|name| versions::is_ref_name(name))
        .take(MAX_TAGS)
        .map(str::to_owned)
        .collect())
}

/// A depth-1 clone of `git_ref` (`None` for the default branch) with hooks, submodules and
/// credential prompts off. Only blobs within the file size cap are fetched, and only the files
/// ingestion reads are checked out.
pub async fn clone_shallow(url: &str, git_ref: Option<&str>) -> laravel::Result<Checkout> {
    clone_docs(url, git_ref, &RepoConfig::default()).await
}

/// [`clone_shallow`] for a library whose `last_good` config stands in for a broken one.
async fn clone_docs(url: &str, git_ref: Option<&str>, last_good: &RepoConfig) -> laravel::Result<Checkout> {
    let config = Ingest::current();
    let remote = remote(url, &config).await?;
    let url = remote.url.as_str();
    let dir = work_dir(&config).join(laravel::str::ulid().to_string().to_lowercase());
    let mut checkout = Checkout {
        dir,
        commit_sha: String::new(),
        docs_oid: None,
        ref_name: String::new(),
        left_out_config: Vec::new(),
        fallback: false,
        rst_text_roots: Vec::new(),
        doc_paths: Vec::new(),
        versioned_folders: Vec::new(),
        warnings: Vec::new(),
        skipped_formats: BTreeMap::new(),
    };
    let dir = checkout.dir.to_string_lossy().into_owned();

    let blob_limit = format!("--filter=blob:limit={}", config.max_file_bytes);
    let mut args = vec!["clone", "--quiet", "--depth", "1", "--single-branch", "--no-tags"];
    args.extend(["--no-recurse-submodules", "--template=", "--no-checkout", &blob_limit]);
    if let Some(name) = git_ref {
        args.extend(["--branch", name]);
    }
    args.extend(["--", url, &dir]);
    clone_within_cap(&config, git_remote(&config, &remote, args)?, &checkout.dir).await?;
    check_out_docs(&config, &mut checkout, last_good).await?;

    checkout.commit_sha = run_git(&config, vec!["-C", &dir, "rev-parse", "HEAD"])
        .await?
        .trim()
        .to_owned();
    checkout.ref_name = match git_ref {
        Some(name) => name.to_owned(),
        None => run_git(&config, vec!["-C", &dir, "symbolic-ref", "--short", "HEAD"])
            .await?
            .trim()
            .to_owned(),
    };
    Ok(checkout)
}

/// The checkout's documentation files that `filter` allows, sorted by path. Skips symlinks and
/// files over the size cap.
pub fn doc_files(checkout: &Checkout, filter: &DocFilter) -> laravel::Result<Vec<DocFile>> {
    let max_file_bytes = Ingest::current().max_file_bytes;
    let mut files = Vec::new();
    let mut pending = vec![checkout.dir.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = entry.file_name();
            let path = relative(&checkout.dir, &entry.path());
            if kind.is_dir() && name != ".git" {
                pending.push(entry.path());
            } else if let Some(format) = kind
                .is_file()
                .then(|| Format::from_path_in(&path, &checkout.rst_text_roots))
                .flatten()
                .filter(|_| filter.allows(&path))
            {
                let bytes = entry.metadata()?.len();
                if bytes > max_file_bytes {
                    continue;
                }
                files.push(DocFile {
                    path,
                    abs: entry.path(),
                    bytes,
                    format,
                    url: None,
                });
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// Every directory above a documentation file `filter` allows.
fn doc_dirs(checkout: &Checkout, filter: &DocFilter) -> Vec<String> {
    let allowed = checkout.doc_paths.iter().filter(|path| filter.allows(path));
    let above = allowed.flat_map(|path| path.match_indices('/').map(|(end, _)| path[..end].to_owned()));
    above.collect::<BTreeSet<_>>().into_iter().collect()
}

/// Absolute, as git reads a relative path given after `-C` from that directory.
pub fn work_dir(config: &Ingest) -> PathBuf {
    let dir = laravel::config().app.base_path.join(&config.work_dir);
    std::path::absolute(&dir).unwrap_or(dir)
}

const MAX_EXAMPLES: usize = 100;
const MAX_EXAMPLE_BYTES: u64 = 64 * 1024;

/// A file in the checked-out commit's tree.
struct Blob {
    path: String,
    /// A plain or executable file, not a symlink or submodule.
    regular: bool,
    /// `None` for a blob the filtered clone left out, as it is over the size cap.
    size: Option<u64>,
}

/// The commit's files, sized from the objects the clone fetched: `ls-tree -l` would need the
/// blobs it left out, which git 2.39 with lazy fetches off fails on (later versions list `BAD`).
async fn list_tree(config: &Ingest, dir: &str) -> laravel::Result<Vec<Blob>> {
    let check = "--batch-check=%(objectname) %(objectsize)";
    let objects = run_git(config, vec!["-C", dir, "cat-file", "--batch-all-objects", check]).await?;
    let sizes: HashMap<&str, u64> = objects
        .lines()
        .filter_map(|line| {
            let (id, size) = line.split_once(' ')?;
            Some((id, size.parse().ok()?))
        })
        .collect();
    let tree = run_git(config, vec!["-C", dir, "ls-tree", "-r", "-z", "HEAD"]).await?;
    Ok(tree
        .split('\0')
        .filter_map(|entry| {
            let (meta, path) = entry.split_once('\t')?;
            let [mode, kind, id] = meta.split_whitespace().collect::<Vec<_>>()[..] else {
                return None;
            };
            Some(Blob {
                path: path.to_owned(),
                regular: kind == "blob" && matches!(mode, "100644" | "100755"),
                size: sizes.get(id).copied(),
            })
        })
        .collect())
}

/// Checks out the regular files ingestion reads, documentation and the root license and config
/// files, that are within the size cap. Symlinks stay out, and blobs over the cap were never
/// fetched. Records the config files left out and where `.txt` files are reStructuredText. The
/// owner config goes first, as the `folders` it lists decide what else is checked out.
async fn check_out_docs(config: &Ingest, checkout: &mut Checkout, last_good: &RepoConfig) -> laravel::Result<()> {
    let dir = checkout.dir.to_string_lossy().into_owned();
    let blobs = list_tree(config, &dir).await?;
    (checkout.rst_text_roots, checkout.warnings) = rst_text_roots(config, &dir, &blobs).await?;
    let fits = |blob: &Blob| blob.regular && blob.size.is_some_and(|bytes| bytes <= config.max_file_bytes);
    let (mut paths, mut bytes) = (Vec::new(), 0);
    for blob in blobs
        .iter()
        .filter(|blob| repo_config::FILES.contains(&blob.path.as_str()))
    {
        if fits(blob) {
            bytes += blob.size.unwrap_or_default();
            paths.push(blob.path.clone());
        } else {
            checkout.left_out_config.push(blob.path.clone());
        }
    }
    check_out(config, &dir, &paths, bytes).await?;
    let (owner, _) = repo_config::load(&checkout.dir, &checkout.left_out_config);
    let (filter, _) = DocFilter::new(owner.as_ref().unwrap_or(last_good));

    let mut foreign_readme = false;
    for blob in blobs.iter().filter(|blob| fits(blob) && is_root_readme(&blob.path)) {
        let object = format!("HEAD:{}", blob.path);
        let text = run_git(config, vec!["-C", &dir, "cat-file", "blob", &object]).await?;
        foreign_readme |= select::mostly_foreign_script(&text);
    }
    let is_doc = |path: &str| Format::from_path_in(path, &checkout.rst_text_roots).is_some();
    // A file the filter rejects, such as a `.github` template, is not an English page of the docs.
    let docs = blobs
        .iter()
        .filter(|blob| fits(blob) && is_doc(&blob.path) && filter.allows(&blob.path));
    let (kept, left_out) = sift(config, &filter, foreign_readme, docs.map(|blob| blob.path.as_str()));
    checkout.doc_paths = kept.iter().map(|path| (*path).to_owned()).collect();
    checkout.warnings.extend(left_out);
    let unread = blobs
        .iter()
        .filter(|blob| blob.regular && filter.allows(&blob.path) && unread_format(&blob.path).is_some());
    let (unread, _) = sift(config, &filter, foreign_readme, unread.map(|blob| blob.path.as_str()));
    for format in unread.into_iter().filter_map(unread_format) {
        *checkout.skipped_formats.entry(format).or_default() += 1;
    }
    checkout.warnings.extend(unread_warning(&checkout.skipped_formats));
    let kept: HashSet<&str> = checkout.doc_paths.iter().map(String::as_str).collect();
    let (mut paths, mut bytes) = (Vec::new(), 0);
    for blob in &blobs {
        let path = blob.path.as_str();
        if fits(blob) && (kept.contains(path) || license::is_file(path)) {
            bytes += blob.size.unwrap_or_default();
            paths.push(blob.path.clone());
        }
    }
    check_out(config, &dir, &paths, bytes).await?;
    check_out_includes(config, checkout, &blobs).await
}

/// The most files the pages' include markers may add to a checkout.
const MAX_INCLUDED_FILES: usize = 2000;

/// Checks out the files the Markdown pages' include markers name (`includes`), which are not
/// documentation themselves: a snippet carries the code they hold.
async fn check_out_includes(config: &Ingest, checkout: &Checkout, blobs: &[Blob]) -> laravel::Result<()> {
    let mut wanted = BTreeSet::new();
    for path in checkout.doc_paths.iter().filter(|path| {
        matches!(
            Format::from_path_in(path, &checkout.rst_text_roots),
            Some(Format::Md | Format::Mdx)
        )
    }) {
        if let Ok(bytes) = files::read_bounded(&checkout.dir.join(path), config.max_file_bytes) {
            wanted.extend(includes::targets(&String::from_utf8_lossy(&bytes), path));
        }
    }
    let (mut paths, mut bytes) = (Vec::new(), 0);
    for blob in blobs.iter().filter(|blob| wanted.contains(&blob.path)) {
        let size = blob.size.filter(|size| *size <= includes::MAX_TARGET_BYTES);
        let doc = Format::from_path_in(&blob.path, &checkout.rst_text_roots).is_some();
        if let (true, false, Some(size), true) = (blob.regular, doc, size, paths.len() < MAX_INCLUDED_FILES) {
            bytes += size;
            paths.push(blob.path.clone());
        }
    }
    check_out(config, &checkout.dir.to_string_lossy(), &paths, bytes).await
}

/// Splits the documentation files at `paths` into those to index and a warning for each class left
/// out: test fixtures and generated files the owner's `folders` do not list, and translations no
/// `folders` entry names ([`DocFilter::lists_translation`]). A translation also stays when `INGEST_INDEX_TRANSLATIONS` is set, the root README is mostly in a
/// non-Latin script or nothing else would be left.
fn sift<'a>(
    config: &Ingest,
    filter: &DocFilter,
    foreign_readme: bool,
    paths: impl Iterator<Item = &'a str>,
) -> (Vec<&'a str>, Vec<String>) {
    let (mut kept, mut translated, mut others) = (Vec::new(), Vec::new(), 0);
    for path in paths {
        match select::classify(path) {
            Class::Translation if !config.index_translations && !filter.lists_translation(path) => {
                translated.push(path)
            }
            Class::Fixture | Class::Generated if !filter.lists(path) => others += 1,
            _ => kept.push(path),
        }
    }
    let mut warnings = Vec::new();
    if (foreign_readme || kept.is_empty()) && !translated.is_empty() {
        kept.extend(translated);
        warnings.push("kept the translated docs: the repository has no English ones".to_owned());
    } else if !translated.is_empty() {
        warnings.push(format!("left out {} translated files", translated.len()));
    }
    if others > 0 {
        warnings.push(format!("left out {others} test or generated files"));
    }
    (kept, warnings)
}

/// Formats that hold documentation and have no reader.
const UNREAD: [&str; 4] = ["textile", "org", "pod", "wiki"];
/// Past this many files in [`UNREAD`] formats a run warns.
const MAX_QUIET_UNREAD: u64 = 5;

/// The extension of a path in an [`UNREAD`] format.
fn unread_format(path: &str) -> Option<String> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    UNREAD.contains(&extension.as_str()).then_some(extension)
}

fn unread_warning(counts: &BTreeMap<String, u64>) -> Option<String> {
    let total: u64 = counts.values().sum();
    let formats: Vec<String> = counts
        .iter()
        .map(|(extension, count)| format!(".{extension} ({count})"))
        .collect();
    (total > MAX_QUIET_UNREAD).then(|| format!("skipped {total} files in unread formats: {}", formats.join(", ")))
}

/// A Sphinx `conf.py` or a docs index is read whole, so it is capped well below a doc file.
const MAX_SPHINX_FILE_BYTES: u64 = 64 * 1024;

/// The directories whose `.txt` files are reStructuredText, read from the tree without checking
/// anything out: a directory whose Sphinx `conf.py` (at the root or up to three directories down)
/// names `.txt` in `source_suffix`, and a root-level `docs/` or `doc/` whose `index.txt` or
/// `contents.txt` starts like reStructuredText. A root `conf.py` marks [`root_conf_dirs`] only, so
/// the `.txt` files of tests and data stay out. The file is scanned as text, never run. One that is
/// a symlink, binary or over 64 KB is skipped with a warning.
async fn rst_text_roots(config: &Ingest, dir: &str, blobs: &[Blob]) -> laravel::Result<(Vec<String>, Vec<String>)> {
    let mut roots = Vec::new();
    let mut warnings = Vec::new();
    for blob in blobs {
        let path = blob.path.as_str();
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        let sphinx_conf = name == "conf.py" && path.matches('/').count() <= 3;
        let docs_index = matches!(parent, "docs" | "doc") && matches!(name, "index.txt" | "contents.txt");
        if !(sphinx_conf || docs_index) || roots.iter().any(|root| root == parent) {
            continue;
        }
        // A blob over the doc cap was never fetched, and reading one would fail the checkout.
        let fits = blob
            .size
            .is_some_and(|bytes| bytes <= MAX_SPHINX_FILE_BYTES.min(config.max_file_bytes));
        if !blob.regular || !fits {
            warnings.push(format!("{path} is not a regular file within 64 KB; ignored"));
            continue;
        }
        let text = run_git(config, vec!["-C", dir, "cat-file", "blob", &format!("HEAD:{path}")]).await?;
        if text.contains('\0') {
            warnings.push(format!("{path} is not text; ignored"));
            continue;
        }
        let rst = match sphinx_conf {
            true => names_txt_suffix(&text),
            false => starts_like_rst(&text),
        };
        if rst {
            match parent {
                "" => roots.extend(root_conf_dirs(blobs)),
                _ => roots.push(parent.to_owned()),
            }
        }
    }
    Ok((roots, warnings))
}

/// The directories a root-level `conf.py`'s `.txt` sources may be in: `docs/`, `doc/`, and those
/// below the root holding an `index.txt` or `contents.txt`, the names of a Sphinx root document.
fn root_conf_dirs(blobs: &[Blob]) -> impl Iterator<Item = String> {
    let indexes = blobs.iter().filter_map(|blob| {
        let (parent, name) = blob.path.rsplit_once('/')?;
        matches!(name, "index.txt" | "contents.txt").then(|| parent.to_owned())
    });
    ["docs", "doc"].map(str::to_owned).into_iter().chain(indexes)
}

/// Whether a `conf.py` sets `source_suffix` to include `.txt`, in its string, list or dict form.
fn names_txt_suffix(conf: &str) -> bool {
    conf.match_indices("source_suffix").any(|(at, key)| {
        let after = &conf[at + key.len()..];
        after[..after.floor_char_boundary(200)].contains(".txt")
    })
}

/// Whether a text opens with a reStructuredText title (underlined, or over- and underlined) or a
/// `.. ` directive.
fn starts_like_rst(text: &str) -> bool {
    let rule = |line: &str| {
        let mut chars = line.chars();
        let first = chars.next();
        line.len() >= 3 && first.is_some_and(|c| "=-~^*#+".contains(c)) && chars.all(|c| Some(c) == first)
    };
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .take(3)
        .collect();
    match lines[..] {
        [first, ..] if first.starts_with(".. ") => true,
        [title, underline, ..] if !rule(title) && rule(underline) => true,
        [overline, _, underline] => rule(overline) && rule(underline),
        _ => false,
    }
}

/// For a repository without docs besides its README: the root README files, in any of their
/// forms, and up to 100 example files of at most 64 KB under a root `examples/` or `example/`,
/// as the config allows. Checks them out and marks the checkout as a fallback.
async fn check_out_fallback(checkout: &mut Checkout, filter: &DocFilter) -> laravel::Result<Vec<DocFile>> {
    let config = Ingest::current();
    let dir = checkout.dir.to_string_lossy().into_owned();
    let mut files = Vec::new();
    let mut examples = 0;
    for blob in list_tree(&config, &dir).await? {
        let Some(bytes) = blob.size.filter(|_| blob.regular && filter.allows(&blob.path)) else {
            continue;
        };
        let format = if is_root_readme(&blob.path) && bytes <= config.max_file_bytes {
            // `README` and `README.txt` read as Markdown.
            Format::from_path(&blob.path).unwrap_or(Format::Md)
        } else if is_example(&blob.path)
            && match select::classify(&blob.path) {
                Class::Translation => config.index_translations || filter.lists_translation(&blob.path),
                Class::Fixture | Class::Generated => filter.lists(&blob.path),
                Class::Doc | Class::History => true,
            }
            && bytes <= MAX_EXAMPLE_BYTES
            && examples < MAX_EXAMPLES
        {
            examples += 1;
            Format::Example
        } else {
            continue;
        };
        files.push(DocFile {
            abs: checkout.dir.join(&blob.path),
            path: blob.path,
            bytes,
            format,
            url: None,
        });
    }
    let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
    let bytes = files.iter().map(|file| file.bytes).sum();
    check_out(&config, &dir, &paths, bytes).await?;
    checkout.fallback = true;
    Ok(files)
}

/// `README`, `README.md`, `.markdown`, `.rst`, `.adoc`, `.rdoc` or `.txt` at the root, in any case.
pub(crate) fn is_root_readme(path: &str) -> bool {
    let (stem, extension) = path.split_once('.').unwrap_or((path, ""));
    !path.contains('/')
        && stem.eq_ignore_ascii_case("readme")
        && ["", "md", "markdown", "rst", "adoc", "rdoc", "txt"]
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
}

pub(crate) fn is_example(path: &str) -> bool {
    path.split_once('/')
        .is_some_and(|(root, _)| matches!(root, "examples" | "example"))
        && example_language(path).is_some()
}

/// Checks out `paths`, which hold `bytes`, unless the clone would then hold more than
/// `INGEST_MAX_CLONE_BYTES`: a tree may name one small blob any number of times.
async fn check_out(config: &Ingest, dir: &str, paths: &[String], bytes: u64) -> laravel::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    if size_of(Path::new(dir)).await? + bytes > config.max_clone_bytes {
        return Err(laravel::Error::msg(format!(
            "repository checkout exceeds {} bytes",
            config.max_clone_bytes
        )));
    }
    let list = Path::new(dir).join(".git/context9-paths");
    std::fs::write(&list, paths.join("\0"))?;
    let from_file = format!("--pathspec-from-file={}", list.display());
    let args = vec!["-C", dir, "checkout", "-q", "HEAD", "--pathspec-file-nul", &from_file];
    run_git(config, args).await?;
    Ok(())
}

/// The remote for `url`: a local one as it is (`INGEST_ALLOW_LOCAL`), else the https URL as
/// [`net::check_url`] parsed it, so git connects to the host that was checked, pinned to the
/// addresses it checked.
async fn remote(url: &str, config: &Ingest) -> laravel::Result<Remote> {
    let local = url.starts_with("file://") || url.starts_with('/');
    if config.allow_local && local {
        return Ok(Remote {
            url: url.to_owned(),
            pin: None,
        });
    }
    if !url.starts_with("https://") {
        return Err(laravel::Error::msg(format!(
            "repository URLs must start with https://, got `{url}`"
        )));
    }
    let (parsed, addresses) = net::check_url(url).await?;
    let named = parsed
        .host_str()
        .is_some_and(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().is_err());
    let pin = (named && !addresses.is_empty()).then(|| pin_for(&parsed, &addresses));
    if pin.is_some() {
        ensure_git_pins(config).await?;
    }
    Ok(Remote {
        url: parsed.into(),
        pin,
    })
}

/// Git ignores a `-c` key it does not know, so a git without `http.curloptResolve` would look the
/// host up again; it is refused for remote URLs. Checked once per process.
async fn ensure_git_pins(config: &Ingest) -> laravel::Result<()> {
    static VERSION: OnceLock<String> = OnceLock::new();
    let version = match VERSION.get() {
        Some(version) => version,
        None => {
            let output = run_git(config, vec!["--version"]).await?;
            VERSION.get_or_init(|| output.trim().to_owned())
        }
    };
    match pins_addresses(version) {
        true => Ok(()),
        false => Err(laravel::Error::msg(format!(
            "{version} cannot pin a remote's address; context9 needs git 2.37 or newer"
        ))),
    }
}

/// Whether `git --version` names a git with `http.curloptResolve` (2.37 or newer).
pub fn pins_addresses(version: &str) -> bool {
    let mut numbers = version
        .trim()
        .strip_prefix("git version ")
        .unwrap_or_default()
        .split(['.', ' '])
        .map(str::parse::<u32>);
    matches!((numbers.next(), numbers.next()), (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= (2, 37))
}

/// `host:port:address[,address]`, the form `http.curloptResolve` takes, with the URL's port or 443.
pub fn pin_for(url: &Url, addresses: &[SocketAddr]) -> String {
    let addresses: Vec<String> = addresses.iter().map(|address| address.ip().to_string()).collect();
    format!(
        "{}:{}:{}",
        url.host_str().unwrap_or_default(),
        url.port_or_known_default().unwrap_or(443),
        addresses.join(",")
    )
}

/// The size of a clone in progress, measured every poll. Git renames files as it writes, so a
/// measurement may fail; the last good size stands until three fail in a row.
#[derive(Debug, Default)]
pub struct SizePoll {
    last: u64,
    failures: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Within,
    Exceeded,
    GiveUp,
}

impl SizePoll {
    pub fn observe(&mut self, measured: Option<u64>, cap: u64) -> Verdict {
        match measured {
            Some(bytes) => (self.last, self.failures) = (bytes, 0),
            None => self.failures += 1,
        }
        match (self.failures, self.last) {
            (3.., _) => Verdict::GiveUp,
            (_, bytes) if bytes > cap => Verdict::Exceeded,
            _ => Verdict::Within,
        }
    }
}

/// Runs the clone, stopping it once `dir` holds more than `INGEST_MAX_CLONE_BYTES`.
// ponytail: the size is polled every 200 ms, so a fast transfer can pass the cap before the kill;
// the check after git exits still fails the clone. Measure the pack stream instead if that matters.
async fn clone_within_cap(config: &Ingest, clone: Process, dir: &Path) -> laravel::Result<()> {
    let exceeds = || laravel::Error::msg(format!("repository transfer exceeds {} bytes", config.max_clone_bytes));
    let clone = clone.start()?;
    let mut poll = SizePoll::default();
    while clone.running() {
        task::sleep(200.milliseconds()).await;
        let error = match poll.observe(size_of(dir).await.ok(), config.max_clone_bytes) {
            Verdict::Within => continue,
            Verdict::Exceeded => exceeds(),
            Verdict::GiveUp => laravel::Error::msg("could not measure the clone size"),
        };
        clone.stop(1.seconds()).await?;
        return Err(error);
    }
    clone.wait().await?.ensure_successful().map_err(failure)?;
    if size_of(dir).await? > config.max_clone_bytes {
        return Err(exceeds());
    }
    Ok(())
}

async fn size_of(dir: &Path) -> laravel::Result<u64> {
    let dir = dir.to_path_buf();
    Ok(task::spawn_blocking(move || files::dir_size(&dir)).await??)
}

async fn run_git(config: &Ingest, args: Vec<&str>) -> laravel::Result<String> {
    let result = git(config, args)?.run().await?.ensure_successful().map_err(failure)?;
    Ok(result.output().into_owned())
}

/// A failed git command as an error a database can store: `-z` output separates paths with NUL
/// bytes, which Postgres refuses, and a workflow step whose error cannot be recorded is tried
/// again and again.
pub fn failure(failed: ProcessFailed) -> laravel::Error {
    laravel::Error::msg(failed.to_string().replace('\0', "\n"))
}

/// Runs a git command that contacts `remote`, as [`git_remote`] builds it.
pub async fn run_git_remote(config: &Ingest, remote: &Remote, args: Vec<&str>) -> laravel::Result<String> {
    let result = git_remote(config, remote, args)?
        .run()
        .await?
        .ensure_successful()
        .map_err(failure)?;
    Ok(result.output().into_owned())
}

/// [`git`] told to connect to the remote's checked addresses (`http.curloptResolve`), so a DNS
/// answer that changed since the check is never used. Commands on a local checkout need no pin.
fn git_remote(config: &Ingest, remote: &Remote, args: Vec<&str>) -> laravel::Result<Process> {
    let pin = remote.pin.as_ref().map(|pin| format!("http.curloptResolve={pin}"));
    let pinned = pin.iter().flat_map(|pin| ["-c", pin.as_str()]).chain(args);
    git(config, pinned.collect())
}

/// `git` with the system and global config ignored, an empty `HOME`, no inherited environment,
/// only the https (and, when allowed, file) transports, no redirects, no symlinks and no lazy
/// fetches of blobs a filtered clone left out.
/// A command that contacts a remote goes through [`git_remote`], which pins the addresses
/// `net::check_url` checked, so DNS rebinding cannot send git elsewhere.
fn git(config: &Ingest, args: Vec<&str>) -> laravel::Result<Process> {
    let home = work_dir(config).join("home");
    std::fs::create_dir_all(&home)?;
    let mut command: Vec<OsString> = ["git", "-c", "core.hooksPath=/dev/null", "-c", "protocol.allow=never"]
        .into_iter()
        .chain(["-c", "protocol.https.allow=always", "-c", "credential.helper="])
        .chain(["-c", "http.followRedirects=false", "-c", "core.symlinks=false"])
        .map(OsString::from)
        .collect();
    if config.allow_local {
        command.extend(["-c", "protocol.file.allow=always"].map(OsString::from));
    }
    command.extend(args.into_iter().map(OsString::from));

    let timeout = i64::try_from(config.clone_timeout_seconds).unwrap_or(i64::MAX);
    Ok(Process::new(command)
        .without_inheriting_env()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .timeout(timeout.seconds()))
}

/// The README's first prose paragraph, skipping badges, images, HTML, lists, tables and quotes.
fn readme_summary(path: &Path) -> Option<String> {
    let max_file_bytes = Ingest::current().max_file_bytes;
    let text = files::read_bounded(path, max_file_bytes).ok()?;
    let doc = parse_markdown(&String::from_utf8_lossy(&text), &ParseOptions::default());
    let paragraph = doc
        .snippets
        .iter()
        .filter(|snippet| snippet.kind == SnippetKind::Info)
        .flat_map(|snippet| snippet.content.split("\n\n"))
        .map(str::trim)
        .find(|block| {
            let badge = block.starts_with("[![") || block.starts_with("![");
            !block.is_empty() && !badge && !block.starts_with(['<', '|', '>', '*', '-', '+'])
        })?;
    Some(
        paragraph
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(300)
            .collect(),
    )
}

fn relative(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
