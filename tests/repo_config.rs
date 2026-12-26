use std::path::PathBuf;

use app::ingest::repo_config::{self, DocFilter, PreviousVersion, RepoConfig};

/// A scratch directory holding `files`, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn with(files: &[(&str, &str)]) -> Dir {
        let dir = std::env::temp_dir()
            .join("context9-repo-config")
            .join(laravel::str::ulid().to_string());
        std::fs::create_dir_all(&dir).unwrap();
        for (name, content) in files {
            std::fs::write(dir.join(name), content).unwrap();
        }
        Dir(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load(json: &str) -> (Option<RepoConfig>, Vec<String>) {
    let dir = Dir::with(&[("context9.json", json)]);
    repo_config::load(&dir.0, &[])
}

/// A file that is valid enough to apply.
fn applied(json: &str) -> (RepoConfig, Vec<String>) {
    let (config, warnings) = load(json);
    (config.expect("applied"), warnings)
}

#[test]
fn precedence() {
    let config = RepoConfig {
        folders: vec!["docs".into()],
        exclude_folders: vec!["docs/internal".into()],
        exclude_files: vec!["CHANGELOG.md".into(), "docs/skip.md".into()],
        ..RepoConfig::default()
    };
    let (filter, warnings) = DocFilter::new(&config);
    assert!(warnings.is_empty(), "{warnings:?}");

    for (path, allowed) in [
        ("docs/a.md", true),
        ("docs/deep/b.mdx", true),
        ("docs/internal/b.md", false),
        ("docs/CHANGELOG.md", false),
        ("docs/skip.md", false),
        ("README.md", false),
        ("docs/node_modules/x.md", false),
        ("docs/.github/x.md", false),
        ("docs/guide.html", true),
        ("other/guide.html", false),
        ("documentation/a.md", false),
    ] {
        assert_eq!(filter.allows(path), allowed, "{path}");
    }

    let (everything, _) = DocFilter::new(&RepoConfig::default());
    assert!(everything.allows("README.md"));
    assert!(everything.allows("a/b/c.rst"));
    assert!(!everything.allows("site/index.html"), "HTML needs a folders entry");
    assert!(!everything.allows("vendor/x/README.md"));
    assert!(!everything.allows("pkg/__pycache__/x.md"));

    let globbed = RepoConfig {
        folders: vec!["/guides/*.md".into(), "./api/**/ref".into()],
        exclude_files: vec!["*.draft.md".into()],
        ..RepoConfig::default()
    };
    let (filter, _) = DocFilter::new(&globbed);
    assert!(filter.allows("guides/a.md"));
    assert!(!filter.allows("guides/sub/a.md"));
    assert!(filter.allows("api/v1/ref/x.md"));
    assert!(!filter.allows("guides/b.draft.md"));
}

#[test]
fn bad_input_warns_and_falls_back() {
    let (config, warnings) = load("{ not json");
    assert_eq!(config, None);
    assert_eq!(warnings.len(), 1, "{warnings:?}");

    let (config, warnings) = applied(r#"{"folders": "docs", "projectTitle": "Kept"}"#);
    assert!(config.folders.is_empty());
    assert_eq!(config.project_title.as_deref(), Some("Kept"));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("`folders` must be a list of strings")),
        "{warnings:?}"
    );

    let (config, warnings) = applied(r#"{"folders": ["[", "docs"]}"#);
    let (filter, glob_warnings) = DocFilter::new(&config);
    assert!(warnings.is_empty());
    assert_eq!(glob_warnings.len(), 1, "{glob_warnings:?}");
    assert!(filter.allows("docs/a.md"));

    let (_, warnings) = load(r#"{"mystery": 1, "$schema": "x", "url": "y", "public_key": "z"}"#);
    assert_eq!(warnings, ["unknown field `mystery` ignored"]);

    let (config, warnings) = load(&format!(r#"{{"description": "{}"}}"#, "x".repeat(70_000)));
    assert_eq!(config, None);
    assert!(warnings[0].contains("larger than"), "{warnings:?}");

    // Short entries, so 10,000 of them fit the 64 KB cap.
    let many = vec!["\"x\""; 10_000].join(",");
    let (config, warnings) = applied(&format!(r#"{{"excludeFiles": [{many}]}}"#));
    assert_eq!(config.exclude_files.len(), 200);
    assert!(warnings.iter().any(|w| w.contains("200")), "{warnings:?}");

    let (config, warnings) = applied(&format!(
        r#"{{"rules": ["{}"], "disallow": "yes", "previousVersions": [{{"tag": "v1", "title": "One"}}, {{"title": "no tag"}}, 3]}}"#,
        "r".repeat(600)
    ));
    assert_eq!(config.rules[0].len(), 500);
    assert!(!config.disallow);
    assert_eq!(
        config.previous_versions,
        [PreviousVersion {
            tag: "v1".into(),
            title: Some("One".into())
        }]
    );
    assert_eq!(warnings.len(), 3, "{warnings:?}");

    for json in ["[]", "null", "3", "\"x\""] {
        let (config, warnings) = load(json);
        assert_eq!(config, None, "{json}");
        assert_eq!(warnings.len(), 1, "{json}");
    }
}

#[test]
fn a_config_file_left_out_of_the_checkout_is_unusable() {
    let dir = Dir::with(&[("context7.json", r#"{"projectTitle": "Seven"}"#)]);

    let (config, warnings) = repo_config::load(&dir.0, &["context9.json".to_owned()]);

    assert_eq!(
        config, None,
        "context7.json does not stand in for a context9.json left out"
    );
    assert_eq!(
        warnings,
        ["context9.json is not a regular file within the size cap; ignored"]
    );
}

#[test]
fn context9_json_wins_over_context7_json() {
    let dir = Dir::with(&[
        ("context9.json", r#"{"projectTitle": "Nine"}"#),
        ("context7.json", r#"{"projectTitle": "Seven"}"#),
    ]);
    let config = repo_config::load(&dir.0, &[]).0.expect("applied");
    assert_eq!(config.project_title.as_deref(), Some("Nine"));
}

#[test]
fn context7_json_is_read_when_alone() {
    let dir = Dir::with(&[("context7.json", r#"{"projectTitle": "Seven", "folders": ["docs"]}"#)]);
    let (config, warnings) = repo_config::load(&dir.0, &[]);
    let config = config.expect("applied");
    assert_eq!(config.project_title.as_deref(), Some("Seven"));
    assert_eq!(config.folders, ["docs"]);
    assert!(warnings.is_empty());

    let none = Dir::with(&[]);
    assert_eq!(repo_config::load(&none.0, &[]), (Some(RepoConfig::default()), vec![]));
}

/// A crawl stays in the start URL's directory, so a path without its slash would widen it.
#[test]
fn a_docs_url_names_a_directory_unless_it_names_a_file() {
    for (raw, kept) in [
        ("https://docs.rs/tomli", "https://docs.rs/tomli/"),
        ("https://docs.rs/tomli/1.2.3", "https://docs.rs/tomli/1.2.3/"),
        ("https://a.test/docs?lang=en", "https://a.test/docs/?lang=en"),
        ("https://a.test/docs/", "https://a.test/docs/"),
        ("https://a.test/docs/index.html", "https://a.test/docs/index.html"),
        ("https://a.test", "https://a.test/"),
    ] {
        assert_eq!(
            repo_config::docs_url(raw).map(String::from).as_deref(),
            Some(kept),
            "{raw}"
        );
    }
}

#[test]
fn docs_url_must_be_plain_https() {
    let long = format!("https://a.test/{}", "x".repeat(500));
    for bad in [
        "http://serde.rs/",
        "serde.rs",
        "https://user:pw@serde.rs/",
        "https://user@serde.rs/",
        "https://127.0.0.1/",
        "https://127.1/",
        "https://[::1]/",
        "https://serde.rs/#derive",
        "https://serde.rs:8443/",
        "https://serde.rs./",
        "https://localhost./",
        &long,
    ] {
        assert!(repo_config::docs_url(bad).is_none(), "{bad}");
    }
    assert_eq!(
        repo_config::docs_url("https://serde.rs/").map(String::from).as_deref(),
        Some("https://serde.rs/")
    );

    let (config, warnings) = applied(r#"{"docsUrl": "https://serde.rs/"}"#);
    assert_eq!(config.docs_url.as_deref(), Some("https://serde.rs/"));
    assert!(warnings.is_empty(), "{warnings:?}");
    for bad in [
        r#""http://serde.rs/""#.to_owned(),
        format!(r#""{long}""#),
        "1".to_owned(),
    ] {
        let (config, warnings) = applied(&format!(r#"{{"docsUrl": {bad}}}"#));
        assert_eq!(config.docs_url, None);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
    }
}
