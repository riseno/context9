//! What a documentation file is, judged from its path (and, for translations, its text), which
//! files of a repository past the caps are indexed, and which sections of its release history.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::config::ingest::Ingest;
use crate::ingest::git::is_root_readme;
use crate::ingest::source::DocFile;

/// Directory names and file stems of release history.
const HISTORY_WORDS: [&str; 10] = [
    "changes",
    "changelog",
    "history",
    "news",
    "releases",
    "release-notes",
    "release_notes",
    "releasenotes",
    "whatsnew",
    "whats-new",
];

/// A file stem starting with one of these is release history too (`CHANGELOG-v2`).
const HISTORY_PREFIXES: [&str; 4] = ["changelog", "release-notes", "release_notes", "releasenotes"];

/// Besides [`DOC_DIRS`], the directories whose files are selected before a repository's others.
const GUIDE_DIRS: [&str; 3] = ["guide", "guides", "manual"];

/// Directories that hold one fragment of the next changelog per file.
const FRAGMENT_DIRS: [&str; 2] = ["changelog.d", "changes.d"];

/// The titles changelog formats give the parts of one release: a release heading with no text of
/// its own leaves only these as snippet titles.
const RELEASE_PARTS: [&str; 13] = [
    "added",
    "changed",
    "deprecated",
    "removed",
    "fixed",
    "security",
    "unreleased",
    "features",
    "bug fixes",
    "breaking changes",
    "major changes",
    "minor changes",
    "patch changes",
];

/// A file name starting with one of these is a guide to upgrading, never a release log.
const GUIDE_PREFIXES: [&str; 3] = ["upgrade", "upgrading", "migrat"];

/// How many of the newest feature releases keep their notes whole: those are the guides to
/// upgrading to them (Django's `docs/releases/5.2.txt` is where a 5.2 upgrade is described).
// ponytail: three fits the releases a project still supports; make it a setting if one needs more.
const WHOLE_FEATURE_NOTES: usize = 3;

/// The languages docs are commonly translated into, as a directory or a file name's ending names
/// them. Not all of ISO 639-1: `docs/nn/`, `examples/cv/` and `Math.PI.md` are English.
const LANGUAGES: &str = "ar bn da de es fa fr he hi hu id it ja ko nb nl pl pt ru sv th tr uk vi zh";

/// Directories of translations, or of pages about translating: only a language tells which.
const TRANSLATION_DIRS: [&str; 8] = [
    "translations",
    "translation",
    "i18n",
    "l10n",
    "locales",
    "locale",
    "lang",
    "languages",
];

const FIXTURE_DIRS: [&str; 11] = [
    "fixtures",
    "fixture",
    "__fixtures__",
    "__tests__",
    "__snapshots__",
    "snapshots",
    "testdata",
    "test_data",
    "test-data",
    "test",
    "tests",
];

/// Under one of these, a directory named like a test tree is documentation about testing.
const DOC_DIRS: [&str; 3] = ["docs", "doc", "documentation"];

/// The generated directory names that, under [`DOC_DIRS`], hold pages about building or vendoring.
const DOC_TOPIC_DIRS: [&str; 3] = ["build", "dist", "vendor"];

const GENERATED_DIRS: [&str; 13] = [
    "node_modules",
    "vendor",
    "third_party",
    "_build",
    "build",
    "dist",
    "site-packages",
    "typedoc",
    "apidocs",
    "api-docs",
    "javadoc",
    "rustdoc",
    "_site",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Doc,
    History,
    Translation,
    Fixture,
    Generated,
}

/// The class of the file at `path`; the first of translation, fixture, generated and history
/// that matches, else [`Class::Doc`].
pub fn classify(path: &str) -> Class {
    if is_translation_path(path) {
        Class::Translation
    } else if is_fixture(path) {
        Class::Fixture
    } else if is_generated(path) {
        Class::Generated
    } else if is_history(path) {
        Class::History
    } else {
        Class::Doc
    }
}

/// Whether `path` is release history: one of its directories, or its file name without the last
/// extension, is a history word, or that name starts like a changelog's, case aside.
pub fn is_history(path: &str) -> bool {
    let stem = stem(path).to_ascii_lowercase();
    dirs(path).any(|dir| is_one_of(dir, &HISTORY_WORDS) || is_one_of(dir, &FRAGMENT_DIRS))
        || is_history_name(&stem)
        // `history` alone as a prefix would take `history_view`, so a version must follow it.
        || stem.strip_prefix("history").is_some_and(|rest| {
            rest.strip_prefix(['-', '_', '.']).is_some_and(|version| {
                version.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())
            })
        })
}

/// The `files` that fit the `max_files` and `max_total_bytes` of `config`, sorted by path, and a
/// warning when some do not. The best are taken until the next would pass a cap: the root README,
/// files under a documentation directory, other READMEs, then the rest, each by depth then path;
/// release history comes after all of these, newest first.
pub fn select_files(files: Vec<DocFile>, config: &Ingest) -> (Vec<DocFile>, Vec<String>) {
    let found = files.len();
    let (history, mut ranked): (Vec<_>, Vec<_>) = files.into_iter().partition(|file| is_history(&file.path));
    ranked.sort_by_cached_key(|file| {
        let path = &file.path;
        let tier = if is_root_readme(path) {
            0
        } else if dirs(path).any(|dir| is_one_of(dir, &DOC_DIRS) || is_one_of(dir, &GUIDE_DIRS)) {
            1
        } else if stem(path).eq_ignore_ascii_case("readme") {
            2
        } else {
            3
        };
        (tier, dirs(path).count(), path.clone())
    });
    let paths: Vec<&str> = history.iter().map(|file| file.path.as_str()).collect();
    let order = newest_history_files(&paths);
    let mut history: Vec<Option<DocFile>> = history.into_iter().map(Some).collect();
    ranked.extend(order.into_iter().filter_map(|index| history[index].take()));

    let mut bytes = 0;
    let fits = ranked
        .iter()
        .take(config.max_files)
        .take_while(|file| {
            bytes += file.bytes;
            bytes <= config.max_total_bytes
        })
        .count();
    let left_out = ranked.split_off(fits);
    ranked.sort_by(|a, b| a.path.cmp(&b.path));
    if left_out.is_empty() {
        return (ranked, Vec::new());
    }
    let warning = format!(
        "kept {fits} of {found} documentation files; left out the rest by depth, most under {}",
        largest_folders(&left_out)
    );
    (ranked, vec![warning])
}

/// The three top-level folders holding the most of `files`, with their counts.
fn largest_folders(files: &[DocFile]) -> String {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for file in files {
        let folder = dirs(&file.path).next().unwrap_or("the root");
        *counts.entry(folder).or_default() += 1;
    }
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|&(folder, count)| (Reverse(count), folder));
    let largest = counts.iter().take(3);
    let largest: Vec<String> = largest.map(|(folder, count)| format!("{folder} ({count})")).collect();
    largest.join(", ")
}

/// The release history a library version indexes: for each of its `files`, given as path and
/// snippet titles in document order, `None` when it is not a release log (kept whole, not counted),
/// else the indexes of the snippets kept, ascending. The logs share `budget` snippets, newest file
/// and newest release first; the newest feature releases' notes stay whole beside them. A budget of
/// 0 keeps none. `project` is the name release headings may start with (`Django 5.2`).
pub fn select_history(project: &str, files: &[(&str, Vec<&str>)], budget: u64) -> Vec<Option<Vec<usize>>> {
    let paths: Vec<&str> = files.iter().map(|(path, _)| *path).collect();
    let whole = match budget {
        0 => Vec::new(),
        _ => whole_release_notes(&paths),
    };
    let mut left = usize::try_from(budget).unwrap_or(usize::MAX);
    let mut selected = vec![None; files.len()];
    for index in newest_history_files(&paths) {
        let (path, titles) = &files[index];
        if !is_release_log(path, titles) {
            continue;
        }
        let mut kept = newest_history(project, titles);
        if !whole.contains(&index) {
            kept.truncate(left);
            left -= kept.len();
        }
        kept.sort_unstable();
        selected[index] = Some(kept);
    }
    selected
}

/// Whether the history file at `path`, its snippets titled `titles`, is capped. An upgrade or
/// migration guide is not, nor is a file only its own name marks as history with no release among
/// its titles (zod's `changelog.mdx` is how to migrate to Zod 4).
fn is_release_log(path: &str, titles: &[&str]) -> bool {
    let name = stem(path).to_ascii_lowercase();
    is_history(path)
        && !GUIDE_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        && (dirs(path).any(|dir| is_one_of(dir, &HISTORY_WORDS) || is_one_of(dir, &FRAGMENT_DIRS))
            || titles
                .iter()
                .any(|title| dotted_version(title).is_some() || is_one_of(title.trim(), &RELEASE_PARTS)))
}

/// The indexes of one history file's snippets, newest release first: in file order, or backwards
/// when the first release its titles name is older than the last.
fn newest_history(project: &str, titles: &[&str]) -> Vec<usize> {
    let project = project.to_ascii_lowercase();
    let mut versions = titles.iter().filter_map(|title| release_version(title, &project));
    let first = versions.next();
    let oldest_first = first
        .zip(versions.next_back())
        .is_some_and(|(first, last)| first < last);
    let mut order: Vec<usize> = (0..titles.len()).collect();
    if oldest_first {
        order.reverse();
    }
    order
}

/// The indexes of history files in the order they take a library's budget: the current logs
/// (`CHANGELOG.md`, no version in the name), then the files named by a version, newest first, then
/// the rest, fragments of the next changelog among them as their numbers are issues'; ties by path.
fn newest_history_files(paths: &[&str]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..paths.len()).collect();
    order.sort_by_cached_key(|&index| {
        let path = paths[index];
        let stem = stem(path);
        let fragment = dirs(path).any(|dir| is_one_of(dir, &FRAGMENT_DIRS));
        let version: Vec<u64> = match fragment {
            true => Vec::new(),
            false => numbers(stem).flatten().collect(),
        };
        let group = match version.is_empty() {
            false => 1,
            true if !fragment && is_history_name(stem) => 0,
            true => 2,
        };
        (group, Reverse(version), path)
    });
    order
}

/// The indexes of the history files kept whole, outside the budget: of those in a history folder
/// and named for a feature release alone (`releases/5.2.txt` or `v3.0.0.rst`, not `5.2.1.txt`), the
/// newest.
fn whole_release_notes(paths: &[&str]) -> Vec<usize> {
    newest_history_files(paths)
        .into_iter()
        .filter(|&index| is_feature_notes(paths[index]))
        .take(WHOLE_FEATURE_NOTES)
        .collect()
}

fn is_feature_notes(path: &str) -> bool {
    let name = stem(path).trim_start_matches(['v', 'V']);
    // `3.0.0` names the release `3.0`.
    let name = match name.matches('.').count() {
        2 => name.strip_suffix(".0").unwrap_or(name),
        _ => name,
    };
    dirs(path).any(|dir| is_one_of(dir, &HISTORY_WORDS))
        && name
            .split_once('.')
            .is_some_and(|(major, minor)| [major, minor].iter().all(|part| part.parse::<u64>().is_ok()))
}

/// The first dotted number in a title, as `8.2.0` in `Version 8.2.0`.
fn dotted_version(title: &str) -> Option<Vec<u64>> {
    numbers(title).find(|number| number.len() > 1)
}

/// The release a heading names: the dotted version it starts with, after at most the lowercase
/// `project` name, `version` or `release`, `v` and punctuation such as `[`.
fn release_version(title: &str, project: &str) -> Option<Vec<u64>> {
    let title = title.to_ascii_lowercase();
    let mut rest = title.as_str();
    for word in [project, "version", "release", "v"] {
        rest = rest.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
        rest = rest.strip_prefix(word).unwrap_or(rest);
    }
    rest.starts_with(|c: char| c.is_ascii_digit())
        .then(|| dotted_version(rest))
        .flatten()
}

/// The numbers of `text`, each split at its dots.
fn numbers(text: &str) -> impl Iterator<Item = Vec<u64>> {
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .map(|run| {
            run.trim_matches('.')
                .split('.')
                .map_while(|part| part.parse().ok())
                .collect::<Vec<u64>>()
        })
        .filter(|number| !number.is_empty())
}

/// Whether a file name without its extension is a history word or starts like a changelog's.
fn is_history_name(stem: &str) -> bool {
    let stem = stem.to_ascii_lowercase();
    is_one_of(&stem, &HISTORY_WORDS) || HISTORY_PREFIXES.iter().any(|prefix| stem.starts_with(prefix))
}

/// Whether `path` says it is a translation: a directory named after a language, a file name
/// ending in a common one (`README.ja.md`, `guide_zh_CN.md`), or a file named after a language
/// somewhere under a translations directory (`locales/ja.md`).
pub fn is_translation_path(path: &str) -> bool {
    let stem = stem(path);
    dirs(path).any(is_language_dir)
        || has_language_suffix(stem)
        || (is_language(stem) && dirs(path).any(|dir| is_one_of(dir, &TRANSLATION_DIRS)))
}

/// Whether more than half the letters in the first 4,000 characters of `text` are of one
/// non-Latin script, Chinese characters and kana counting as one.
pub fn mostly_foreign_script(text: &str) -> bool {
    let mut letters = 0;
    let mut scripts = [0; 7];
    for letter in text.chars().take(4_000).filter(|c| c.is_alphabetic()) {
        letters += 1;
        let script = match letter {
            '\u{3040}'..='\u{30ff}'
            | '\u{3400}'..='\u{4dbf}'
            | '\u{4e00}'..='\u{9fff}'
            | '\u{f900}'..='\u{faff}'
            | '\u{ff66}'..='\u{ff9f}'
            | '\u{20000}'..='\u{2fa1f}' => 0,
            '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7af}' => 1,
            '\u{0400}'..='\u{052f}' => 2,
            '\u{0900}'..='\u{097f}' => 3,
            '\u{0600}'..='\u{06ff}' | '\u{0750}'..='\u{077f}' => 4,
            '\u{0e00}'..='\u{0e7f}' => 5,
            '\u{0590}'..='\u{05ff}' => 6,
            _ => continue,
        };
        scripts[script] += 1;
    }
    scripts.into_iter().any(|count| count * 2 > letters)
}

fn is_fixture(path: &str) -> bool {
    dirs(path)
        .take_while(|dir| !is_one_of(dir, &DOC_DIRS))
        .any(|dir| is_one_of(dir, &FIXTURE_DIRS))
}

fn is_generated(path: &str) -> bool {
    let mut in_docs = false;
    dirs(path).any(|dir| {
        in_docs |= is_one_of(dir, &DOC_DIRS);
        is_one_of(dir, &GENERATED_DIRS) && !(in_docs && is_one_of(dir, &DOC_TOPIC_DIRS))
    })
}

/// Whether a `.` or `_` in `stem` is followed by nothing but a locale.
fn has_language_suffix(stem: &str) -> bool {
    stem.match_indices(['.', '_']).any(|(at, separator)| {
        let suffix = &stem[at + 1..];
        // `find_by_id` and `log_it` are English names.
        let english = separator == "_" && ["id", "it"].iter().any(|word| suffix.eq_ignore_ascii_case(word));
        // `_pt`, `_es`, `_nb`, `_sv` and `_da` also end code names (`quickstart_pt`,
        // `train_nb`): after an all-caps name (`README_es`) only.
        let code = separator == "_"
            && is_one_of(suffix, &["pt", "es", "nb", "sv", "da"])
            && stem[..at].contains(char::is_lowercase);
        !english && !code && is_language(suffix)
    })
}

/// Whether a directory is named after a language: [`is_language`] but a bare `id` or `it`, which
/// are common English folder names (`docs/id/`, `src/it/`).
pub fn is_language_dir(name: &str) -> bool {
    is_language(name) && !is_one_of(name, &["id", "it"])
}

/// `ja`, `zh-CN`, `pt_BR`, `zh-Hans`: one of the [`LANGUAGES`], with an optional two-letter region
/// or Chinese script.
pub fn is_language(name: &str) -> bool {
    let (language, region) = name
        .split_once(['-', '_'])
        .map_or((name, None), |(language, region)| (language, Some(region)));
    region.is_none_or(|region| {
        (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
            || (language.eq_ignore_ascii_case("zh") && is_one_of(region, &["hans", "hant"]))
    }) && LANGUAGES
        .split_ascii_whitespace()
        .any(|code| language.eq_ignore_ascii_case(code))
}

fn is_one_of(name: &str, words: &[&str]) -> bool {
    words.iter().any(|word| name.eq_ignore_ascii_case(word))
}

/// The directory names of `path`, outermost first.
fn dirs(path: &str) -> impl Iterator<Item = &str> {
    path.rsplit_once('/').into_iter().flat_map(|(dirs, _)| dirs.split('/'))
}

/// The file name of `path` without its last extension.
fn stem(path: &str) -> &str {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn check(rule: fn(&str) -> bool, expected: bool, paths: &[&str]) {
        for path in paths {
            assert_eq!(rule(path), expected, "{path}");
        }
    }

    fn is_fixture(path: &str) -> bool {
        classify(path) == Class::Fixture
    }

    fn is_classed_generated(path: &str) -> bool {
        classify(path) == Class::Generated
    }

    #[test]
    fn history() {
        check(
            is_history,
            true,
            &[
                "CHANGELOG.md",
                "docs/CHANGELOG-v2.md",
                "HISTORY-1.2.rst",
                "history_v2.md",
                "release-notes/3.0.md",
                "docs/release-notes-3.md",
                "docs/releasenotes/x.rst",
                "changelog.d/123.fix.md",
                "changes.d/4.md",
                "docs/releases/5.0.txt",
                "packages/foo/CHANGELOG.md",
                "docs/changelog-format.md",
            ],
        );
        check(
            is_history,
            false,
            &[
                "docs/releasing.md",
                "src/history_view.rs",
                "docs/history-api.md",
                "docs/upgrading.md",
                "docs/migration/v2.md",
            ],
        );
    }

    #[test]
    fn a_release_log_names_releases_unless_a_history_folder_holds_it() {
        assert!(is_release_log("CHANGELOG.md", &["Version 8.2.0"]));
        assert!(is_release_log("CHANGELOG.md", &["Fixed"]));
        assert!(is_release_log("docs/releases/index.txt", &["Releases"]));
        assert!(!is_release_log(
            "docs/v4/changelog.mdx",
            &["Error customization", "drops .deepPartial"]
        ));
        assert!(!is_release_log("docs/upgrading.md", &["2.0.0"]));
        for guide in [
            "docs/releases/migrating.md",
            "whats-new/Upgrade-3.md",
            "news/upgrading.rst",
        ] {
            assert!(!is_release_log(guide, &["2.0.0"]), "{guide}");
        }
    }

    #[test]
    fn newest_sections_come_first_whichever_way_the_file_is_written() {
        let order = |titles: &[&str]| newest_history("Django", titles);
        assert_eq!(order(&["3.2.0 (2024-01-05)", "Fixed", "1.0.0"]), [0, 1, 2]);
        assert_eq!(order(&["1.0.0", "Fixed", "[v3.2.0]"]), [2, 1, 0]);
        assert_eq!(order(&["Version 1.9.0", "Django 1.10 release notes"]), [1, 0]);
        assert_eq!(order(&["Added", "Python 3"]), [0, 1]);
        // Only a release turns the file around.
        assert_eq!(order(&["Dropping Python 1.0", "3.0.0", "2.0.0"]), [0, 1, 2]);
    }

    #[test]
    fn release_logs_share_the_budget_and_other_files_are_left_alone() {
        let files = [
            ("docs/guide.md", vec!["2.0.0"]),
            ("CHANGELOG-1.md", vec!["1.1.0", "1.2.0", "1.3.0"]),
            ("CHANGELOG.md", vec!["2.1.0", "2.0.0"]),
            ("docs/releases/5.2.md", vec!["5.2", "Fixed"]),
        ];
        assert_eq!(
            select_history("x", &files, 3),
            [None, Some(vec![2]), Some(vec![0, 1]), Some(vec![0, 1])]
        );
        assert_eq!(
            select_history("x", &files, 0),
            [None, Some(vec![]), Some(vec![]), Some(vec![])]
        );
    }

    #[test]
    fn newest_files_come_first() {
        let paths = [
            "docs/releases/1.0.txt",
            "docs/releases/index.txt",
            "docs/releases/5.2.txt",
            "docs/releases/5.10.txt",
            "docs/releases/5.2.1.txt",
            "packages/b/CHANGELOG.md",
            "CHANGELOG.md",
            "changelog.d/900.fix.md",
        ];
        let order: Vec<&str> = newest_history_files(&paths).into_iter().map(|at| paths[at]).collect();
        assert_eq!(
            order,
            [
                "CHANGELOG.md",
                "packages/b/CHANGELOG.md",
                "docs/releases/5.10.txt",
                "docs/releases/5.2.1.txt",
                "docs/releases/5.2.txt",
                "docs/releases/1.0.txt",
                "changelog.d/900.fix.md",
                "docs/releases/index.txt",
            ]
        );
    }

    #[test]
    fn the_newest_feature_releases_keep_their_notes_whole() {
        let paths = [
            "docs/releases/4.2.txt",
            "docs/releases/6.0.txt",
            "docs/releases/6.0.1.txt",
            "docs/releases/5.2.txt",
            "release-notes/v6.1.md",
            "docs/releases/security.txt",
            "docs/6.2.md",
        ];
        let whole: Vec<&str> = whole_release_notes(&paths).into_iter().map(|at| paths[at]).collect();
        assert_eq!(
            whole,
            [
                "release-notes/v6.1.md",
                "docs/releases/6.0.txt",
                "docs/releases/5.2.txt"
            ]
        );
    }

    #[test]
    fn a_patch_zero_names_a_feature_release() {
        let paths = [
            "doc/whatsnew/v2.1.0.rst",
            "doc/whatsnew/v2.1.1.rst",
            "doc/whatsnew/v3.0.0.rst",
            "doc/whatsnew/2.2.0.rst",
            "doc/whatsnew/v2.0.0.rst",
        ];
        let whole: Vec<&str> = whole_release_notes(&paths).into_iter().map(|at| paths[at]).collect();
        assert_eq!(
            whole,
            [
                "doc/whatsnew/v3.0.0.rst",
                "doc/whatsnew/2.2.0.rst",
                "doc/whatsnew/v2.1.0.rst"
            ]
        );
    }

    #[test]
    fn translations() {
        check(
            is_translation_path,
            true,
            &[
                "docs/ja/index.md",
                "docs/zh-CN/a.md",
                "docs/pt_BR/a.md",
                "docs_src/translations/de/x.md",
                "site/i18n/fr/y.md",
                "README.ja.md",
                "README.zh-CN.md",
                "guide_zh.md",
                "locales/ja.md",
                "docs/zh-Hans/a.md",
                "docs/zh-hant/a.md",
                "README.ZH-HANT.md",
                "README.zh_CN.md",
                "guide_zh_Hans.md",
                "guide_pt_BR.md",
                "README.id.md",
                "README.it.md",
                "README_es.md",
                "README_pt.md",
                "README_nb.md",
                "README_sv.md",
                "README_da.md",
                "docs/sv/a.md",
                "docs/da/a.md",
                "docs/nb/a.md",
                "packages/es/README.md",
                "docs/id-ID/a.md",
                "docs/it-IT/a.md",
                "locales/id.md",
            ],
        );
        check(
            is_translation_path,
            false,
            &[
                "docs/en/index.md",
                "docs/en-US/a.md",
                "docs/index.md",
                "docs/de-tails.md",
                "docs/in/x.md",
                "docs/go/x.md",
                "docs/ja.md",
                "docs/topics/i18n/index.txt",
                "docs/locales/en.md",
                "src/io/README.md",
                "docs/ml/a.md",
                "docs/ts/a.md",
                "docs/tv/a.md",
                "docs/cr/a.md",
                "docs/cs/a.md",
                "guide_ts.md",
                "docs/kv/a.md",
                "docs/os/a.md",
                "docs/ee/a.md",
                "docs/lb/a.md",
                "docs/ng/a.md",
                "docs/ms/a.md",
                "docs/rn/a.md",
                "docs/az/a.md",
                "docs/expr.ne.md",
                "docs/Math.PI.md",
                "docs/filter_lt.md",
                "docs/find_by_id.md",
                "docs/log_it.md",
                "docs/quickstart_pt.md",
                "examples/train_nb.ipynb",
                "docs/quickstart_sv.md",
                "docs/usage_da.md",
                "docs/nn/layers.md",
                "examples/cv/README.md",
                "docs/sw/service-workers.md",
                "docs/tk/widgets.md",
                "boards/st/nucleo/doc/index.rst",
                "lite/delegates/gpu/gl/README.md",
                "docs/ca/certificates.md",
                "docs/ha/replication.md",
                "docs/ps/powershell.md",
                "docs/usage_es.md",
                "docs/id/a.md",
                "src/it/a.md",
            ],
        );
    }

    #[test]
    fn fixtures() {
        check(
            is_fixture,
            true,
            &[
                "test/fixtures/a.md",
                "tests/data/x.md",
                "src/__tests__/a.md",
                "__snapshots__/x.md",
                "clients/client-ec2/test/snapshots/req/a.md",
                "testdata/a.txt",
            ],
        );
        check(
            is_fixture,
            false,
            &[
                "docs/testing.md",
                "docs/testing/index.md",
                "docs/tests/index.md",
                "contrib/tests.md",
                "spec/README.md",
                "specs/api.md",
            ],
        );
    }

    #[test]
    fn generated() {
        check(
            is_classed_generated,
            true,
            &[
                "docs/api/typedoc/classes/X.md",
                "docs/_build/a.rst",
                "site/node_modules/x/README.md",
                "vendor/x/README.md",
                "build/a.md",
                "site/dist/a.md",
                "docs/node_modules/x/README.md",
            ],
        );
        check(
            is_classed_generated,
            false,
            &[
                "docs/api/index.md",
                "docs/build/a.md",
                "doc/dist/a.md",
                "documentation/vendor/a.md",
            ],
        );
    }

    #[test]
    fn the_first_class_that_matches_wins() {
        assert_eq!(classify("test/ja/CHANGELOG.md"), Class::Translation);
        assert_eq!(classify("test/vendor/CHANGELOG.md"), Class::Fixture);
        assert_eq!(classify("vendor/x/CHANGELOG.md"), Class::Generated);
        assert_eq!(classify("CHANGELOG.md"), Class::History);
        assert_eq!(classify("README.md"), Class::Doc);
    }

    #[test]
    fn foreign_script() {
        assert!(mostly_foreign_script("このライブラリは文書を検索するためのものです。"));
        assert!(mostly_foreign_script("Эта библиотека ищет документацию."));
        assert!(!mostly_foreign_script(
            "Call the function with a name such as 你好 to greet someone in the reply."
        ));
        assert!(!mostly_foreign_script(""));
        let late = format!("{}{}", "a".repeat(4_000), "あ".repeat(9_000));
        assert!(!mostly_foreign_script(&late));
    }
}
