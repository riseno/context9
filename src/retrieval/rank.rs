//! What retrieval knows about a snippet beyond its scores.

/// Directory names and file stems of release history.
const HISTORY_WORDS: [&str; 9] = [
    "changes",
    "changelog",
    "history",
    "news",
    "releases",
    "release-notes",
    "release_notes",
    "whatsnew",
    "whats-new",
];

/// Whether `path` is release history: one of its directories, or its file name without the last
/// extension, is a history word, case aside. `docs/releases/5.0.txt` and `CHANGES.rst` are;
/// `docs/releasing.md` and `src/history_view.rs` are not.
pub fn is_history(path: &str) -> bool {
    let (dirs, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    dirs.split('/')
        .chain([stem])
        .any(|part| HISTORY_WORDS.iter().any(|word| part.eq_ignore_ascii_case(word)))
}
