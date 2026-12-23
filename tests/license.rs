mod support;

use std::path::PathBuf;

use app::ingest::license;
use support::MIT;

const APACHE: &str = "Apache License\nVersion 2.0, January 2004";

#[test]
fn is_file_accepts_licence_names() {
    for path in [
        "LICENSE",
        "LICENCE.md",
        "COPYING",
        "COPYING.txt",
        "LICENSE-MIT",
        "LICENSE-APACHE",
        "MIT-LICENSE.txt",
        "license",
    ] {
        assert!(license::is_file(path), "{path}");
    }
}

#[test]
fn is_file_refuses_notices_and_code() {
    for path in [
        "LICENSE-THIRD-PARTY",
        "LICENSE-THIRD-PARTY.md",
        "THIRD-PARTY-LICENSE",
        "LICENSES-NOTICE.txt",
        "LICENSE-NOTICES",
        "license-dependencies.txt",
        "BUNDLED-LICENSE",
        "license.js",
        "license.py",
        "LICENSE.json",
        "docs/LICENSE",
    ] {
        assert!(!license::is_file(path), "{path}");
    }
}

/// A directory holding `files`, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn with(files: &[(&str, &str)]) -> Scratch {
        let dir = std::env::temp_dir().join(format!("context9-license-{}", laravel::str::ulid()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn detect_ignores_a_lone_third_party_file() {
    for (files, expected) in [
        (vec![("LICENSE-THIRD-PARTY", MIT)], None),
        (
            vec![("LICENSE-THIRD-PARTY", MIT), ("LICENSE", APACHE)],
            Some("Apache-2.0"),
        ),
        (vec![("LICENSE-MIT", MIT)], Some("MIT")),
    ] {
        let dir = Scratch::with(&files);
        assert_eq!(license::detect(&dir.0).as_deref(), expected, "{files:?}");
    }
}
