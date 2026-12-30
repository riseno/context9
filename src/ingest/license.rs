//! SPDX identifiers from a repository's license file.

use std::path::Path;

use crate::ingest::files;

/// The words a licence file's name starts or ends with, case aside.
const FILE_WORDS: [&str; 3] = ["license", "licence", "copying"];
const FILE_EXTENSIONS: [&str; 3] = [".md", ".txt", ".rst"];
/// Words of the files that list other projects' licences, which never speak for the project.
const NOTICE_WORDS: [&str; 7] = [
    "third",
    "party",
    "notice",
    "notices",
    "dependencies",
    "bundled",
    "vendor",
];
/// A file of code, such as a site's `license.js`, is not a licence text.
const CODE_EXTENSIONS: [&str; 7] = ["js", "ts", "py", "rs", "json", "html", "css"];

/// The license texts' identifying phrases are near the top; this bounds a hostile file's read.
const MAX_BYTES: u64 = 64 * 1024;

/// Each license's SPDX identifier, the phrase that names it, and a phrase it must also hold.
const LICENSES: [(&str, &str, Option<&str>); 16] = [
    ("MIT", "permission is hereby granted, free of charge", None),
    ("Apache-2.0", "apache license", Some("version 2.0")),
    (
        "BSD-3-Clause",
        "redistribution and use in source and binary forms",
        Some("neither the name"),
    ),
    (
        "BSD-2-Clause",
        "redistribution and use in source and binary forms",
        None,
    ),
    (
        "ISC",
        "permission to use, copy, modify, and/or distribute this software for any purpose",
        None,
    ),
    ("MPL-2.0", "mozilla public license", Some("2.0")),
    ("GPL-3.0-only", "gnu general public license", Some("version 3")),
    ("GPL-2.0-only", "gnu general public license", Some("version 2")),
    ("LGPL-3.0-only", "gnu lesser general public license", Some("version 3")),
    (
        "LGPL-2.1-only",
        "gnu lesser general public license",
        Some("version 2.1"),
    ),
    ("AGPL-3.0-only", "gnu affero general public license", Some("version 3")),
    ("BSL-1.0", "boost software license", None),
    (
        "PostgreSQL",
        "permission to use, copy, modify, and distribute this software and its documentation for any purpose, without fee, and without a written agreement",
        None,
    ),
    ("EPL-2.0", "eclipse public license", Some("2.0")),
    (
        "Zlib",
        "this software is provided 'as-is', without any express or implied warranty",
        Some("altered source versions must be plainly marked"),
    ),
    ("Artistic-2.0", "artistic license 2.0", None),
];

/// Whether `path` is a licence file at the repository root, as projects name them: `LICENSE`,
/// `licence.md`, `COPYING`, `LICENSE-MIT`, `MIT-LICENSE.txt`. Third-party notices
/// (`LICENSE-THIRD-PARTY`) and code (`license.js`) are not.
pub fn is_file(path: &str) -> bool {
    let words = words(path);
    let named = |word: Option<&String>| word.is_some_and(|word| FILE_WORDS.contains(&word.as_str()));
    let notice = words.iter().any(|word| NOTICE_WORDS.contains(&word.as_str()));
    let code = path
        .rsplit_once('.')
        .is_some_and(|(_, extension)| CODE_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()));
    !path.contains('/') && (named(words.first()) || named(words.last())) && !notice && !code
}

/// The name's words, lowercase, without its extension: `MIT-LICENSE.txt` is `mit` and `license`.
fn words(name: &str) -> Vec<String> {
    let name = name.to_ascii_lowercase();
    let stem = FILE_EXTENSIONS
        .iter()
        .find_map(|extension| name.strip_suffix(extension))
        .unwrap_or(&name);
    stem.split(['-', '_', '.']).map(str::to_owned).collect()
}

/// The license of the licence files at the root of `dir`, one of [`LICENSES`], else `None`. A
/// plain `LICENSE` (or `COPYING`) speaks for the project, and the others (`LICENSE-MIT`) only
/// without one, so third-party notices never do.
pub fn detect(dir: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| is_file(name))
        .collect();
    names.sort();
    let plain = |name: &String| words(name).len() == 1;
    if names.iter().any(plain) {
        names.retain(plain);
    }
    names
        .iter()
        .find_map(|name| identify(&files::read_head(&dir.join(name), MAX_BYTES).ok()?))
}

/// The license named first in a licence file's text, so third-party notices after a project's own
/// license don't count.
fn identify(text: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    LICENSES
        .iter()
        .filter_map(|(id, phrase, also)| {
            let at = text.find(phrase)?;
            // Licenses named by the same phrase are told apart by which further phrase comes first.
            let also_at = match also {
                Some(also) => text.find(also)?,
                None => usize::MAX,
            };
            Some(((at, also_at), *id))
        })
        .min()
        .map(|(_, id)| id.to_owned())
}

/// The identifier [`detect`] uses for an SPDX identifier or a host's license key, as `mit`,
/// `apache-2.0` or `gpl-3.0`.
pub fn known(key: &str) -> Option<&'static str> {
    LICENSES.iter().map(|(id, _, _)| *id).find(|id| {
        id.eq_ignore_ascii_case(key) || id.strip_suffix("-only").is_some_and(|id| id.eq_ignore_ascii_case(key))
    })
}

/// Why a library under this licence (`None`: none found) is not indexed on demand.
pub fn not_indexed(license: Option<&str>) -> String {
    format!(
        "licence {} is not an OSI-approved licence we index",
        license.unwrap_or("none")
    )
}
