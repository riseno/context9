//! Folders of a repository that hold an older version of its docs, such as `docs-v3` beside
//! `docs`.

use std::cmp::Reverse;
use std::collections::HashSet;

/// Longer paths and names would not fit `docs_folder` or a version a request can name.
const MAX_PATH_CHARS: usize = 300;
const MAX_NAME_CHARS: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionedFolder {
    /// `/`-separated, from the repository root.
    pub path: String,
    /// `v3`, `v3.x`.
    pub label: String,
    /// The folder of the current docs this one is an older copy of.
    pub base: String,
}

/// The versioned folders among `dirs` (every directory of the checkout's docs), newest first:
/// `<base>-v<N>`, `_v<N>` or `.v<N>` (then `.x` or `.<digits>`) beside `<base>`, where `<base>`
/// is `docs` or `doc` (`api-v2` beside `api` is as likely the newer one), and Docusaurus'
/// `versioned_docs/version-<X>` beside `docs`.
pub fn detect(dirs: &[String]) -> Vec<VersionedFolder> {
    let known: HashSet<&str> = dirs.iter().map(String::as_str).collect();
    let mut found: Vec<VersionedFolder> = known
        .iter()
        .filter_map(|path| versioned(path))
        .filter(|folder| known.contains(folder.base.as_str()))
        .collect();
    found.sort_by_cached_key(|folder| (Reverse(order(&folder.label)), folder.path.clone()));
    found
}

pub fn in_folder(path: &str, folders: &[VersionedFolder]) -> bool {
    folders.iter().any(|folder| under(path, &folder.path))
}

pub(crate) fn under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

/// Of `folders`, in order: up to `room` whose label neither `taken` nor an earlier folder has,
/// then those skipped for their label, then those past `room`.
pub fn pick<'a>(
    folders: impl IntoIterator<Item = &'a VersionedFolder>,
    taken: &[&str],
    room: usize,
) -> [Vec<&'a VersionedFolder>; 3] {
    let [mut picked, mut collided, mut over]: [Vec<&VersionedFolder>; 3] = Default::default();
    for folder in folders {
        let same = |label: &str| label.eq_ignore_ascii_case(&folder.label);
        if taken.iter().any(|label| same(label)) || picked.iter().any(|other| same(&other.label)) {
            collided.push(folder);
        } else if picked.len() < room {
            picked.push(folder);
        } else {
            over.push(folder);
        }
    }
    [picked, collided, over]
}

fn versioned(path: &str) -> Option<VersionedFolder> {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    if path.chars().count() > MAX_PATH_CHARS || name.len() > MAX_NAME_CHARS {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let (number, base) = match parent.strip_suffix("versioned_docs") {
        Some(above) if above.is_empty() || above.ends_with('/') => {
            let number = lower.strip_prefix("version-")?;
            let number = number.strip_prefix('v').unwrap_or(number);
            let valid = number
                .split('.')
                .enumerate()
                .all(|(index, part)| digits(part) || (index > 0 && part == "x"));
            (valid.then_some(number)?, format!("{above}docs"))
        }
        _ => {
            let (stem, number) = ["-v", "_v", ".v"].into_iter().find_map(|separator| {
                let (stem, number) = lower.rsplit_once(separator)?;
                let (major, minor) = number.split_once('.').map_or((number, None), |(a, b)| (a, Some(b)));
                let valid = digits(major) && minor.is_none_or(|minor| minor == "x" || digits(minor));
                (valid && matches!(stem, "docs" | "doc")).then_some((stem, number))
            })?;
            let base = &path[..path.len() - name.len() + stem.len()];
            (number, base.to_owned())
        }
    };
    Some(VersionedFolder {
        path: path.to_owned(),
        label: format!("v{number}"),
        base,
    })
}

fn digits(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
}

/// Sorts labels by their numbers; `x` is the newest of its line.
fn order(label: &str) -> Vec<u64> {
    label[1..]
        .split('.')
        .map(|part| part.parse().unwrap_or(u64::MAX))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(dirs: &[&str]) -> Vec<(String, String, String)> {
        let dirs: Vec<String> = dirs.iter().map(|dir| (*dir).to_owned()).collect();
        detect(&dirs)
            .into_iter()
            .map(|folder| (folder.path, folder.label, folder.base))
            .collect()
    }

    fn folder(path: &str, label: &str, base: &str) -> (String, String, String) {
        (path.to_owned(), label.to_owned(), base.to_owned())
    }

    #[test]
    fn docs_v3_beside_docs() {
        assert_eq!(found(&["docs", "docs-v3"]), [folder("docs-v3", "v3", "docs")]);
    }

    #[test]
    fn zod_layout() {
        assert_eq!(
            found(&["packages", "packages/docs", "packages/docs-v3", "packages/docs-v3/blog"]),
            [folder("packages/docs-v3", "v3", "packages/docs")]
        );
    }

    #[test]
    fn underscore_and_dot_forms() {
        assert_eq!(
            found(&["docs", "docs_v2", "docs.v1.x", "docs-V3.1"]),
            [
                folder("docs-V3.1", "v3.1", "docs"),
                folder("docs_v2", "v2", "docs"),
                folder("docs.v1.x", "v1.x", "docs"),
            ]
        );
    }

    #[test]
    fn a_folder_without_its_base_is_not_a_version() {
        assert_eq!(found(&["docs-v3", "site/docs"]), []);
        assert_eq!(found(&["versioned_docs", "versioned_docs/version-3.x"]), []);
    }

    #[test]
    fn only_a_docs_folder_has_suffixed_versions() {
        assert_eq!(
            found(&["docs/api", "docs/api-v2", "packages/client", "packages/client-v2"]),
            []
        );
        assert_eq!(found(&["mydocs", "mydocs-v2", "docs-api", "docs-api.v2"]), []);
        assert_eq!(found(&["Doc", "Doc_v1"]), [folder("Doc_v1", "v1", "Doc")]);
    }

    #[test]
    fn docs_v_and_docs_vx_are_not_versions() {
        assert_eq!(found(&["docs", "docs-v", "docs-vX", "docs-v3.", "docs-v3.1.2"]), []);
    }

    #[test]
    fn docusaurus_versioned_docs() {
        assert_eq!(
            found(&[
                "website/docs",
                "website/versioned_docs",
                "website/versioned_docs/version-3.x"
            ]),
            [folder("website/versioned_docs/version-3.x", "v3.x", "website/docs")]
        );
    }

    fn folders(paths: &[&str]) -> Vec<VersionedFolder> {
        let dirs = paths
            .iter()
            .flat_map(|path| [versioned(path).unwrap().base, (*path).to_owned()]);
        detect(&dirs.collect::<Vec<_>>())
    }

    fn paths<'a>(folders: &[&'a VersionedFolder]) -> Vec<&'a str> {
        folders.iter().map(|folder| folder.path.as_str()).collect()
    }

    #[test]
    fn two_folders_one_label_keeps_the_first() {
        let folders = folders(&["b/docs-v3", "a/docs-v3"]);
        let [picked, collided, over] = pick(&folders, &[], 9);
        assert_eq!(
            (paths(&picked), paths(&collided), paths(&over)),
            (vec!["a/docs-v3"], vec!["b/docs-v3"], vec![])
        );
        assert!(in_folder("b/docs-v3/x.md", &folders) && !in_folder("b/docs-v30/x.md", &folders));
    }

    #[test]
    fn at_most_n_newest() {
        let folders = folders(&["docs-v2", "docs-v10", "docs-v9", "docs-v9.x", "docs-v1"]);
        let [picked, collided, over] = pick(&folders, &["V10"], 2);
        assert_eq!(paths(&picked), ["docs-v9.x", "docs-v9"]);
        assert_eq!(paths(&collided), ["docs-v10"]);
        assert_eq!(paths(&over), ["docs-v2", "docs-v1"]);
    }
}
