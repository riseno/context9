//! SPDX identifiers from a repository's license file.

use std::io::Read;
use std::path::Path;

pub const FILES: [&str; 5] = ["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "LICENCE"];

/// The license texts' identifying phrases are near the top; this bounds a hostile file's read.
const MAX_BYTES: u64 = 64 * 1024;

/// The license of the files at the root of `dir`: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause,
/// ISC, MPL-2.0 or GPL-3.0-only, else `None`.
pub fn detect(dir: &Path) -> Option<String> {
    let text = FILES.iter().find_map(|name| read_head(&dir.join(name)))?;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let has = |phrase: &str| text.contains(phrase);

    let id = if has("permission is hereby granted, free of charge") {
        "MIT"
    } else if has("apache license") && has("version 2.0") {
        "Apache-2.0"
    } else if has("redistribution and use in source and binary forms") {
        if has("neither the name") {
            "BSD-3-Clause"
        } else {
            "BSD-2-Clause"
        }
    } else if has("permission to use, copy, modify, and/or distribute this software for any purpose") {
        "ISC"
    } else if has("mozilla public license") && has("2.0") {
        "MPL-2.0"
    } else if has("gnu general public license") && has("version 3") {
        "GPL-3.0-only"
    } else {
        return None;
    };
    Some(id.to_owned())
}

fn read_head(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
