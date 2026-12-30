//! Include markers in Markdown pages, resolved from the repository so a snippet carries the code
//! it stands for: FastAPI's `{* ../../docs_src/app.py hl[2] *}` and MkDocs' snippet syntax
//! (`--8<-- "path"`, `--8<-- "path:3:8"`, `--8<-- "path:section"`, and the block form listing one
//! path a line between two `--8<--` lines). A marker whose target cannot be read is dropped:
//! never shown as text.

use std::collections::BTreeSet;

/// A target file larger than this is not included.
pub const MAX_TARGET_BYTES: u64 = 64 * 1024;
/// A page grows by at most this many bytes of included files, so a hostile page naming one file a
/// thousand times stays bounded.
const MAX_INCLUDED_BYTES: usize = 256 * 1024;

/// One marker: the path it names, and what it asks of the file.
#[derive(Debug, PartialEq)]
struct Marker<'a> {
    path: &'a str,
    pick: Pick<'a>,
    /// FastAPI's marker stands for a code block of its own; a snippet is put in as it is.
    fenced: bool,
}

#[derive(Debug, PartialEq)]
enum Pick<'a> {
    All,
    /// `path:first:last`, 1-based and inclusive.
    Lines(usize, usize),
    /// `path:name`: between `--8<-- [start:name]` and `--8<-- [end:name]`.
    Section(&'a str),
}

/// The page's lines, with the markers each holds. `None` for a line that holds none.
fn markers(text: &str) -> impl Iterator<Item = (&str, Option<Marker<'_>>)> {
    let (mut fenced, mut block) = (false, false);
    text.split_inclusive('\n').map(move |line| {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
        }
        if let Some(rest) = trimmed.strip_prefix("--8<--") {
            let rest = rest.trim();
            if rest.is_empty() {
                block = !block;
                return (line, Some(Marker::none()));
            }
            return (line, Some(snippet(rest).unwrap_or_else(Marker::none)));
        }
        if block {
            return (line, Some(snippet(trimmed).unwrap_or_else(Marker::none)));
        }
        let fastapi = trimmed.strip_prefix("{*").and_then(|rest| rest.strip_suffix("*}"));
        match fastapi.and_then(|inner| inner.split_whitespace().next()) {
            Some(path) if !fenced => (
                line,
                Some(Marker {
                    path,
                    pick: Pick::All,
                    fenced: true,
                }),
            ),
            _ => (line, None),
        }
    })
}

impl Marker<'_> {
    /// A marker line that names nothing (the `--8<--` of a block): dropped.
    fn none() -> Self {
        Marker {
            path: "",
            pick: Pick::All,
            fenced: false,
        }
    }
}

/// `"path"`, `"path:3:8"`, `"path:name"` or the same unquoted.
fn snippet(rest: &str) -> Option<Marker<'_>> {
    let spec = rest.trim().trim_matches(['"', '\'']);
    let (path, pick) = match spec.split_once(':') {
        Some((path, range)) => {
            let numbers: Vec<Option<usize>> = range.split(':').map(|part| part.parse().ok()).collect();
            let pick = match numbers[..] {
                [Some(first), Some(last)] => Pick::Lines(first, last),
                [Some(first)] => Pick::Lines(first, usize::MAX),
                _ => Pick::Section(range),
            };
            (path, pick)
        }
        None => (spec, Pick::All),
    };
    (!path.is_empty()).then_some(Marker {
        path,
        pick,
        fenced: false,
    })
}

/// The files `path` may mean, from the page `doc` (both `/`-separated, relative to the checkout):
/// beside the page, else from the repository's root. A path out of the repository has none.
fn candidates(doc: &str, path: &str) -> Vec<String> {
    if path.is_empty() {
        return Vec::new();
    }
    let dir = doc.rsplit_once('/').map_or("", |(dir, _)| dir);
    let from_root = path.trim_start_matches('/');
    [format!("{dir}/{path}"), from_root.to_owned()]
        .iter()
        .filter_map(|path| normalized(path))
        .collect()
}

fn normalized(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Every file the page's markers may name, as repository paths, for a checkout to hold.
pub fn targets(text: &str, doc: &str) -> BTreeSet<String> {
    markers(text)
        .filter_map(|(_, marker)| marker)
        .flat_map(|marker| candidates(doc, marker.path))
        .collect()
}

/// `text` with each marker replaced by what it names, as `read` gives the file at a repository
/// path (`None`: missing or unreadable), else by nothing.
pub fn expand(text: &str, doc: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut included = 0;
    for (line, marker) in markers(text) {
        let Some(marker) = marker else {
            out.push_str(line);
            continue;
        };
        let found = candidates(doc, marker.path)
            .iter()
            .find_map(|path| read(path))
            .and_then(|file| picked(&file, &marker.pick))
            .filter(|file| included + file.len() <= MAX_INCLUDED_BYTES);
        let Some(file) = found else {
            continue;
        };
        included += file.len();
        if marker.fenced {
            let language = marker.path.rsplit_once('.').map_or("", |(_, extension)| extension);
            out.push_str(&format!("```{language}\n{}\n```\n", file.trim_end()));
        } else {
            out.push_str(&file);
            if !file.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

/// The `start:name` or `end:name` of a `--8<-- [start:name]` line, as snippet files mark sections.
fn mark(line: &str) -> Option<&str> {
    line.split_once("--8<-- [")?.1.split_once(']').map(|(mark, _)| mark)
}

/// The part of `file` a marker asks for, without the section marks of other snippets.
fn picked(file: &str, pick: &Pick) -> Option<String> {
    let lines: Vec<&str> = file.lines().collect();
    let chosen: Vec<&str> = match pick {
        Pick::All => lines,
        Pick::Lines(first, last) => {
            let skip = first.saturating_sub(1);
            lines
                .into_iter()
                .skip(skip)
                .take(last.saturating_add(1).saturating_sub((*first).max(1)))
                .collect()
        }
        Pick::Section(name) => {
            let at = |kind: &str, from: usize| {
                let wanted = format!("{kind}:{name}");
                lines[from..].iter().position(|line| mark(line) == Some(&wanted))
            };
            let start = at("start", 0)?;
            let end = start + at("end", start)?;
            lines[start + 1..end].to_vec()
        }
    };
    let kept: Vec<&str> = chosen.into_iter().filter(|line| mark(line).is_none()).collect();
    Some(kept.join("\n"))
}
