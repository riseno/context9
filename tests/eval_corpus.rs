use std::collections::HashSet;

use app::ingest::license;
use serde::Deserialize;

#[derive(Deserialize)]
struct Library {
    slug: String,
    repo: String,
    #[serde(rename = "ref")]
    git_ref: String,
    /// `None` where `license::detect` finds no licence in the repository's layout.
    license: Option<String>,
}

#[test]
fn corpus_is_pinned_and_unique() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/eval/libraries.json");
    let libraries: Vec<Library> = serde_json::from_str(&std::fs::read_to_string(path).expect(path)).expect("json");

    assert!(libraries.len() >= 12, "{} libraries", libraries.len());
    let mut slugs = HashSet::new();
    for library in &libraries {
        let slug = &library.slug;
        let parts: Vec<&str> = slug.trim_start_matches('/').split('/').collect();
        assert!(slug.starts_with('/') && parts.len() == 2, "{slug}");
        assert_eq!(*slug, slug.to_lowercase(), "{slug}");
        assert_eq!(*slug, format!("/{}", library.repo.to_lowercase()), "{slug}");
        assert!(slugs.insert(slug.clone()), "{slug} twice");
        assert!(
            !["", "main", "master", "HEAD", "latest"].contains(&library.git_ref.as_str()),
            "{slug} is not pinned: `{}`",
            library.git_ref
        );
        if let Some(key) = &library.license {
            assert!(license::known(key).is_some(), "{slug}: unknown licence {key}");
        }
    }
}
