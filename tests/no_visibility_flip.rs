//! No script or workflow changes the repository's visibility.

use std::{fs, path::Path};

/// Every file under `dir`, as its path from the repository root and its text.
fn files(dir: &str) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for entry in fs::read_dir(root.join(dir)).unwrap() {
        let entry = entry.unwrap();
        let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            found.extend(files(&path));
        } else if let Ok(text) = fs::read_to_string(entry.path()) {
            found.push((path, text));
        }
    }
    found
}

#[test]
fn no_script_changes_visibility() {
    for (path, text) in files("scripts").into_iter().chain(files(".github")) {
        assert!(!text.contains("--visibility"), "{path} changes visibility");
    }
}
