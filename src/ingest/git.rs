//! Fetches a repository ref into a scratch directory without trusting its content.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use laravel::process::Process;
use laravel::time::ToSpan;

use crate::config::ingest::Ingest;

/// A shallow clone that is deleted when dropped.
#[derive(Debug)]
pub struct Checkout {
    pub dir: PathBuf,
    pub commit_sha: String,
    pub ref_name: String,
}

impl Drop for Checkout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug)]
pub struct DocFile {
    /// Relative to the checkout, `/`-separated.
    pub path: String,
    pub abs: PathBuf,
    pub bytes: u64,
}

const SKIPPED_DIRS: [&str; 5] = [".git", "node_modules", "vendor", "target", "dist"];

/// The commit `git_ref` (a branch or tag; `None` for the default branch) points at, and the ref's name.
pub async fn resolve_ref(url: &str, git_ref: Option<&str>) -> laravel::Result<(String, String)> {
    let config = ingest_config();
    check_url(url, &config)?;
    let mut args = vec!["ls-remote", "--symref", "--", url];
    args.extend(git_ref.map_or(vec!["HEAD"], |name| vec![name]));
    let output = run_git(&config, args).await?;

    let mut sha = None;
    let mut name = git_ref.map(str::to_owned);
    for line in output.lines() {
        if let Some(symref) = line.strip_prefix("ref: refs/heads/") {
            name.get_or_insert_with(|| symref.split('\t').next().unwrap_or_default().to_owned());
        } else if let Some((hash, reference)) = line.split_once('\t') {
            // A peeled annotated tag (`^{}`) names the commit rather than the tag object.
            if sha.is_none() || reference.ends_with("^{}") {
                sha = Some(hash.to_owned());
            }
        }
    }
    match (sha, name) {
        (Some(sha), Some(name)) => Ok((sha, name)),
        _ => Err(laravel::Error::msg(format!(
            "ref `{}` not found in {url}",
            git_ref.unwrap_or("HEAD")
        ))),
    }
}

/// A depth-1 clone of `git_ref` (`None` for the default branch) with hooks, submodules and
/// credential prompts off.
pub async fn clone_shallow(url: &str, git_ref: Option<&str>) -> laravel::Result<Checkout> {
    let config = ingest_config();
    check_url(url, &config)?;
    let dir = work_dir(&config).join(laravel::str::ulid().to_string().to_lowercase());
    let mut checkout = Checkout {
        dir,
        commit_sha: String::new(),
        ref_name: String::new(),
    };
    let dir = checkout.dir.to_string_lossy().into_owned();

    let mut args = vec!["clone", "--quiet", "--depth", "1", "--single-branch", "--no-tags"];
    args.extend(["--no-recurse-submodules", "--template="]);
    if let Some(name) = git_ref {
        args.extend(["--branch", name]);
    }
    args.extend(["--", url, &dir]);
    run_git(&config, args).await?;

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

/// The checkout's Markdown files, sorted by path. Skips vendored directories, symlinks and files
/// over the size cap; fails when the file count or total size is over its cap.
pub fn doc_files(checkout: &Checkout) -> laravel::Result<Vec<DocFile>> {
    let config = ingest_config();
    let mut files = Vec::new();
    let mut total = 0;
    let mut pending = vec![checkout.dir.clone()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = entry.file_name();
            if kind.is_dir() && !SKIPPED_DIRS.iter().any(|skipped| name == *skipped) {
                pending.push(entry.path());
            } else if kind.is_file() && is_markdown(&entry.path()) {
                let bytes = entry.metadata()?.len();
                if bytes > config.max_file_bytes {
                    continue;
                }
                total += bytes;
                files.push(DocFile {
                    path: relative(&checkout.dir, &entry.path()),
                    abs: entry.path(),
                    bytes,
                });
                if files.len() > config.max_files {
                    return Err(laravel::Error::msg(format!(
                        "too many documentation files (more than {})",
                        config.max_files
                    )));
                }
                if total > config.max_total_bytes {
                    return Err(laravel::Error::msg(format!(
                        "documentation is larger than {} bytes",
                        config.max_total_bytes
                    )));
                }
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

fn ingest_config() -> Ingest {
    laravel::config().section::<Ingest>().clone()
}

fn work_dir(config: &Ingest) -> PathBuf {
    laravel::config().app.base_path.join(&config.work_dir)
}

fn check_url(url: &str, config: &Ingest) -> laravel::Result<()> {
    let local = url.starts_with("file://") || url.starts_with('/');
    if url.starts_with("https://") || (config.allow_local && local) {
        return Ok(());
    }
    Err(laravel::Error::msg(format!(
        "repository URLs must start with https://, got `{url}`"
    )))
}

/// Runs `git` with the system and global config ignored, an empty `HOME`, no inherited
/// environment, and only the https (and, when allowed, file) transports. Returns stdout.
async fn run_git(config: &Ingest, args: Vec<&str>) -> laravel::Result<String> {
    let home = work_dir(config).join("home");
    std::fs::create_dir_all(&home)?;
    let mut command: Vec<OsString> = ["git", "-c", "core.hooksPath=/dev/null", "-c", "protocol.allow=never"]
        .into_iter()
        .chain(["-c", "protocol.https.allow=always", "-c", "credential.helper="])
        .map(OsString::from)
        .collect();
    if config.allow_local {
        command.extend(["-c", "protocol.file.allow=always"].map(OsString::from));
    }
    command.extend(args.into_iter().map(OsString::from));

    let timeout = i64::try_from(config.clone_timeout_seconds).unwrap_or(i64::MAX);
    let result = Process::new(command)
        .without_inheriting_env()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .timeout(timeout.seconds())
        .run()
        .await?
        .ensure_successful()?;
    Ok(result.output().into_owned())
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown"))
}

fn relative(root: &Path, path: &Path) -> String {
    let relative = path.strip_prefix(root).unwrap_or(path);
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
