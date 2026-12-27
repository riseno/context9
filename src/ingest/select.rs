//! What a documentation file is, judged from its path (and, for translations, its text).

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

/// Directories that hold one fragment of the next changelog per file.
const FRAGMENT_DIRS: [&str; 2] = ["changelog.d", "changes.d"];

/// ISO 639-1 without `en` and without the codes that are more often directory names: `as`, `be`,
/// `by`, `id`, `io`, `is`, `it`, `kv`, `ml`, `my`, `no`, `os`, `or`, `so`, `to`, `ts` and the like.
const LANGUAGES: &str = "aa ab ae af ak am an ar av ay ba bg bi bm bn bo br bs ca ce ch co cu cv cy da de dv dz el eo \
    es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia ie ig ii ik iu \
    ja jv ka kg ki kj kk kl km kn ko kr ks ku kw ky la lg li ln lo lt lu lv mg mh mi mk mn mr mt \
    na nb nd ne nl nn nr nv ny oc oj om pa pi pl ps pt qu rm ro ru rw sa sc sd se sg si sk sl sm \
    sn sq sr ss st su sv sw ta te tg th ti tk tl tn tr tt tw ty ug uk ur uz ve vi vo wa wo xh yi \
    yo za zh zu";

/// The languages a file name's ending may name, as docs are commonly translated into them: names
/// such as `Math.PI.md` and `filter_lt.md` end in other codes.
const SUFFIX_LANGUAGES: &str = "ar bn de es fa fr he hi hu id it ja ko nl pl pt ru th tr uk vi zh";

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

const FIXTURE_DIRS: [&str; 13] = [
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
    "spec",
    "specs",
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
        || is_one_of(&stem, &HISTORY_WORDS)
        || HISTORY_PREFIXES.iter().any(|prefix| stem.starts_with(prefix))
        // `history` alone as a prefix would take `history_view`, so a version must follow it.
        || stem.strip_prefix("history").is_some_and(|rest| {
            rest.strip_prefix(['-', '_', '.']).is_some_and(|version| {
                version.trim_start_matches('v').starts_with(|c: char| c.is_ascii_digit())
            })
        })
}

/// Whether `path` says it is a translation: a directory named after a language, a file name
/// ending in a common one (`README.ja.md`, `guide_zh_CN.md`), or a file named after a language
/// somewhere under a translations directory (`locales/ja.md`).
pub fn is_translation_path(path: &str) -> bool {
    let stem = stem(path);
    dirs(path).any(|dir| is_locale(dir, LANGUAGES))
        || has_language_suffix(stem)
        || (is_locale(stem, LANGUAGES) && dirs(path).any(|dir| is_one_of(dir, &TRANSLATION_DIRS)))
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

/// Whether a `.` or `_` in `stem` is followed by nothing but a locale of [`SUFFIX_LANGUAGES`].
fn has_language_suffix(stem: &str) -> bool {
    stem.match_indices(['.', '_']).any(|(at, separator)| {
        let suffix = &stem[at + 1..];
        // `find_by_id` and `log_it` are English names.
        let english = separator == "_" && ["id", "it"].iter().any(|word| suffix.eq_ignore_ascii_case(word));
        !english && is_locale(suffix, SUFFIX_LANGUAGES)
    })
}

/// `ja`, `zh-CN`, `pt_BR`, `zh-Hans`: one of the `languages`, with an optional two-letter region
/// or Chinese script.
fn is_locale(name: &str, languages: &str) -> bool {
    let (language, region) = name
        .split_once(['-', '_'])
        .map_or((name, None), |(language, region)| (language, Some(region)));
    region.is_none_or(|region| {
        (region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()))
            || (language.eq_ignore_ascii_case("zh") && is_one_of(region, &["hans", "hant"]))
    }) && languages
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
