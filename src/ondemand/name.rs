//! What an agent typed as a library name or ID, and whether it names a library.

use context9_core::LibraryId;

use crate::ingest::register::{self, NON_GIT_PREFIXES};

const MAX_NAME_CHARS: usize = 100;

/// The trimmed name when it looks like a package name: an ASCII letter, digit or `@`, then at
/// most 99 letters, digits and `._@/-`, and no `..`. Agents also pass phrases as the name; those
/// never reach a registry.
pub fn plausible(name: &str) -> Option<&str> {
    let name = name.trim();
    let mut chars = name.chars();
    let first = chars.next()?;
    let valid = (first.is_ascii_alphanumeric() || first == '@')
        && name.len() <= MAX_NAME_CHARS
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '@' | '/' | '-'))
        && !name.contains("..");
    valid.then_some(name)
}

/// Lowercase ASCII letters and digits only, without a trailing `js`: `Next.js` and `nextjs` are
/// both `next`, and `js` stays `js`.
pub fn normalize(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    match name.strip_suffix("js") {
        Some(stem) if !stem.is_empty() => stem.to_owned(),
        _ => name,
    }
}

/// Whether `asked` names the library with this title or slug: equal after [`normalize`] to the
/// title, or [`names_id`].
pub fn is_match(asked: &str, title: &str, slug: &str) -> bool {
    let normalized = normalize(asked);
    names_id(asked, slug) || (!normalized.is_empty() && normalized == normalize(title))
}

/// Whether `asked` is the library's whole ID, `owner/name` or `/owner/name`, case aside.
pub fn is_id(asked: &str, slug: &str) -> bool {
    let asked = asked.trim().trim_matches('/');
    asked.contains('/') && asked.eq_ignore_ascii_case(slug.trim_matches('/'))
}

/// Whether `asked` is the library's ID ([`is_id`]) or the name in it: equal after [`normalize`] to
/// the slug's last segment (the part after `~` for other git hosts). Unlike a title, no owner
/// writes it.
pub fn names_id(asked: &str, slug: &str) -> bool {
    if is_id(asked, slug) {
        return true;
    }
    let asked = normalize(asked);
    let segment = slug.rsplit('/').next().unwrap_or_default();
    let segment = segment.rsplit('~').next().unwrap_or_default();
    !asked.is_empty() && asked == normalize(segment)
}

/// The GitHub `(owner, name)` a plain `/owner/name` ID stands for, its version ignored. `None` for
/// the IDs of other kinds and hosts (`/websites/…`, `/github.com/o~n`) and for parts GitHub would
/// not have: an owner with a dot, a part that starts with anything but a letter or digit.
pub fn github_repo(id: &LibraryId) -> Option<(String, String)> {
    let (owner, name) = (id.org.as_str(), id.project.as_str());
    let starts_plain = |part: &str| part.starts_with(|c: char| c.is_ascii_alphanumeric());
    if NON_GIT_PREFIXES.contains(&owner) || owner.contains('.') || !starts_plain(owner) || !starts_plain(name) {
        return None;
    }
    let repo = register::parse_repo(&format!("{owner}/{name}")).ok()?;
    (repo.slug == id.slug()).then(|| (owner.to_owned(), name.to_owned()))
}
