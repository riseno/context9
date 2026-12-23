//! Which indexed version answers a requested one: an exact label, else the highest version a
//! semver requirement matches, else the closest below it in the same major, else the default.

use std::cmp::Reverse;

use semver::{Op, Version, VersionReq};

/// Longer requests match nothing.
pub const MAX_REQUEST_CHARS: usize = 100;

#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    pub label: &'a str,
    pub is_default: bool,
}

/// An index into the candidates, and how it was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    Exact(usize),
    Resolved(usize),
    Fallback(usize),
}

/// `None` only when nothing matches and no candidate is the default.
pub fn resolve(requested: &str, candidates: &[Candidate<'_>]) -> Option<Resolution> {
    let fallback = || {
        candidates
            .iter()
            .position(|candidate| candidate.is_default)
            .map(Resolution::Fallback)
    };
    let requested = requested.trim();
    if requested.is_empty() || requested.chars().count() > MAX_REQUEST_CHARS || requested.chars().any(char::is_control)
    {
        return fallback();
    }
    let wanted = without_v(requested).to_lowercase();
    if let Some(index) = candidates
        .iter()
        .position(|candidate| without_v(candidate.label).to_lowercase() == wanted)
    {
        return Some(Resolution::Exact(index));
    }
    let Ok(requirement) = VersionReq::parse(without_v(requested)) else {
        return fallback();
    };
    let versions: Vec<(usize, Version)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| Some((index, parse_label(candidate.label)?)))
        .collect();
    let highest = |matching: &dyn Fn(&Version) -> bool| {
        versions
            .iter()
            .filter(|(_, version)| matching(version))
            .max_by(|(_, a), (_, b)| a.cmp(b))
            .map(|(index, _)| Resolution::Resolved(*index))
    };
    highest(&|version| requirement.matches(version))
        .or_else(|| match requirement.comparators.as_slice() {
            // A bare `15.4.3` is a caret requirement too.
            [wanted] if wanted.op == Op::Caret => {
                let floor = Version {
                    major: wanted.major,
                    minor: wanted.minor.unwrap_or(0),
                    patch: wanted.patch.unwrap_or(0),
                    pre: wanted.pre.clone(),
                    build: semver::BuildMetadata::EMPTY,
                };
                highest(&|version| {
                    version.major == floor.major
                        && (floor.major != 0 || version.minor == floor.minor)
                        && (version.pre.is_empty() || !floor.pre.is_empty())
                        && *version < floor
                })
            }
            _ => None,
        })
        .or_else(fallback)
}

/// `v15.4`, `15`, `15.4.3-rc.1` as a version (missing parts are 0); anything else, such as `main`
/// or `release/1.x`, is `None`.
pub fn parse_label(label: &str) -> Option<Version> {
    let bare = without_v(label);
    let core = bare.find(['-', '+']).unwrap_or(bare.len());
    let missing = 2_usize.checked_sub(bare[..core].matches('.').count())?;
    Version::parse(&format!("{}{}{}", &bare[..core], ".0".repeat(missing), &bare[core..])).ok()
}

/// Newest first: labels that are versions by descending semver, then the others alphabetically.
pub fn sort_newest(labels: &mut [String]) {
    labels.sort_by_cached_key(|label| newest_first(label));
}

/// The candidate [`sort_newest`] puts first.
pub fn newest(candidates: &[Candidate<'_>]) -> Option<usize> {
    (0..candidates.len()).min_by_key(|&index| newest_first(candidates[index].label))
}

fn newest_first(label: &str) -> (bool, Reverse<Option<Version>>, String) {
    let version = parse_label(label);
    (version.is_none(), Reverse(version), label.to_owned())
}

fn without_v(label: &str) -> &str {
    match label.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => rest,
        _ => label,
    }
}
