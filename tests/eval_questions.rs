use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use app::eval::question::{self, Kind};
use app::retrieval::rank::is_history;
use serde_json::Value;

/// The slugs of `eval/libraries.json`.
fn corpus() -> HashSet<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("eval/libraries.json");
    let libraries: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    libraries
        .as_array()
        .unwrap()
        .iter()
        .map(|library| library["slug"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn question_set_is_complete() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let questions = question::load(&root.join("eval/questions")).expect("questions");
    let slugs = corpus();

    let mut per_library: BTreeMap<&str, usize> = BTreeMap::new();
    for asked in &questions {
        assert!(slugs.contains(&asked.library), "{}: {}", asked.id, asked.library);
        *per_library.entry(&asked.library).or_default() += 1;
        let words = asked.query.split_whitespace().count();
        assert!((5..=60).contains(&words), "{}: {words} words", asked.id);
        assert!(!asked.expect.is_empty(), "{}", asked.id);
        for expected in &asked.expect {
            assert!(
                !expected.path.is_empty() && !expected.path.starts_with('/'),
                "{}: {}",
                asked.id,
                expected.path
            );
            let copies = |heading: &String| heading.trim().eq_ignore_ascii_case(asked.query.trim());
            assert!(
                !expected.heading.as_ref().is_some_and(copies),
                "{} copies its heading",
                asked.id
            );
        }
    }
    let kinds = |wanted: &[Kind]| questions.iter().filter(|asked| wanted.contains(&asked.kind)).count();

    assert!(questions.len() >= 110, "{} questions", questions.len());
    assert!(per_library.len() >= 12, "{per_library:?}");
    assert!(per_library.values().all(|count| *count >= 9), "{per_library:?}");
    assert!(per_library["/django/django"] >= 12, "{per_library:?}");
    assert!(kinds(&[Kind::Version]) >= 10);
    assert!(kinds(&[Kind::Troubleshoot]) >= 5);
    assert!(kinds(&[Kind::Api, Kind::Howto]) >= 20);
}

#[test]
fn version_upgrade_questions_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let set = root.join("eval/questions/version-upgrade.json");
    let file: Value = serde_json::from_slice(&std::fs::read(set).expect("version-upgrade.json")).unwrap();
    let ids: HashSet<&str> = file["questions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|asked| asked["id"].as_str().unwrap())
        .collect();
    let mut questions = question::load(&root.join("eval/questions")).expect("questions");
    questions.retain(|asked| ids.contains(asked.id.as_str()));
    let corpus = corpus();

    assert!(questions.len() >= 12, "{} questions", questions.len());
    for asked in &questions {
        assert!(corpus.contains(&asked.library), "{}: {}", asked.id, asked.library);
    }
    let expecting = |history: bool| {
        questions
            .iter()
            .filter(|asked| {
                asked
                    .expect
                    .iter()
                    .any(|expected| is_history(&expected.path) == history)
            })
            .count()
    };
    assert!(expecting(true) >= 4);
    assert!(expecting(false) >= 4);
}
