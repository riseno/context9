//! The title of a snippet that no heading names.

use context9_parser::{Format, MAX_TITLE_CHARS, clean};

/// The document's title, else one made from its path: `README.md`, `index.*` and a URL ending in
/// `/` take the directory's name, other files their stem, with `-` and `_` as spaces and the first
/// letter capitalised. One line of at most `MAX_TITLE_CHARS`; the path itself when that is all
/// there is.
pub fn fallback_title(doc_title: Option<&str>, path: &str) -> String {
    doc_title
        .and_then(|title| clean(title, MAX_TITLE_CHARS))
        .or_else(|| from_path(path))
        .or_else(|| clean(path, MAX_TITLE_CHARS))
        .unwrap_or_default()
}

/// Whether `path` is the source's own front page, which the library's title names.
pub fn is_root_index(path: &str) -> bool {
    !path.contains('/') && is_index(path)
}

fn is_index(name: &str) -> bool {
    let stem = stem(name).to_ascii_lowercase();
    stem == "readme" || stem == "index"
}

/// `name` without a documentation extension; another dot, as in `v1.2`, stays.
fn stem(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, extension)) if Format::from_path(name).is_some() || extension.eq_ignore_ascii_case("txt") => stem,
        _ => name,
    }
}

fn from_path(path: &str) -> Option<String> {
    // A website's path keeps its URL's query.
    let path = path.split_once('?').map_or(path, |(path, _)| path);
    let mut segments = path.rsplit('/');
    let name = segments.next()?;
    let name = match name.is_empty() || is_index(name) {
        true => segments.next()?,
        false => stem(name),
    };
    let words = clean(&name.replace(['-', '_'], " "), MAX_TITLE_CHARS)?;
    let mut chars = words.chars();
    let first = chars.next()?;
    clean(&first.to_uppercase().chain(chars).collect::<String>(), MAX_TITLE_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readme_without_h1_takes_the_parent_directory() {
        assert_eq!(fallback_title(None, "serde/README.md"), "Serde");
        assert_eq!(fallback_title(None, "serde_core/readme.md"), "Serde core");
        assert!(is_root_index("README.md"));
        assert!(is_root_index("index.rst"));
        assert!(!is_root_index("serde/README.md"));
        assert!(!is_root_index("crates-io.md"));
    }

    #[test]
    fn docs_getting_started_md_becomes_getting_started() {
        assert_eq!(fallback_title(None, "docs/getting-started.md"), "Getting started");
        assert_eq!(fallback_title(None, "docs/release_v1.2"), "Release v1.2");
    }

    #[test]
    fn index_pages_take_the_directory() {
        assert_eq!(fallback_title(None, "docs/guide/index.mdx"), "Guide");
        assert_eq!(fallback_title(None, "site.test/docs/index.html"), "Docs");
        assert_eq!(fallback_title(None, "site.test/docs/"), "Docs");
        assert_eq!(fallback_title(None, "site.test/docs/install?lang=en/us"), "Install");
    }

    #[test]
    fn a_front_matter_title_wins() {
        assert_eq!(
            fallback_title(Some("  The\nGuide "), "docs/getting-started.md"),
            "The Guide"
        );
        assert_eq!(fallback_title(Some(" "), "docs/getting-started.md"), "Getting started");
    }

    #[test]
    fn an_overlong_path_title_is_cut() {
        let title = fallback_title(None, &format!("docs/{}.md", "é".repeat(300)));
        assert_eq!(title.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn a_path_without_words_is_its_own_title() {
        assert_eq!(fallback_title(None, "docs/__.md"), "docs/__.md");
        assert_eq!(fallback_title(None, "index.md"), "index.md");
    }
}
