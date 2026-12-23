//! SPDX identifiers from a repository's license file.

use std::path::Path;

use crate::ingest::files;

pub const FILES: [&str; 5] = ["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "LICENCE"];

/// The license texts' identifying phrases are near the top; this bounds a hostile file's read.
const MAX_BYTES: u64 = 64 * 1024;

/// Each license's SPDX identifier, the phrase that names it, and a phrase it must also hold.
const LICENSES: [(&str, &str, Option<&str>); 12] = [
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
];

/// The license of the files at the root of `dir`, one of [`LICENSES`], else `None`. The license
/// named first wins, so third-party notices after a project's own license don't count.
pub fn detect(dir: &Path) -> Option<String> {
    let text = FILES
        .iter()
        .find_map(|name| files::read_head(&dir.join(name), MAX_BYTES).ok())?;
    let text = String::from_utf8_lossy(&text)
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
