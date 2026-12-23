use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use app::eval::question::{self, Kind};
use serde_json::Value;

#[test]
fn question_set_is_complete() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let questions = question::load(&root.join("eval/questions")).expect("questions");
    let corpus: Value = serde_json::from_slice(&std::fs::read(root.join("eval/libraries.json")).unwrap()).unwrap();
    let slugs: HashSet<&str> = corpus
        .as_array()
        .unwrap()
        .iter()
        .map(|library| library["slug"].as_str().unwrap())
        .collect();

    let mut per_library: BTreeMap<&str, usize> = BTreeMap::new();
    for asked in &questions {
        assert!(
            slugs.contains(asked.library.as_str()),
            "{}: {}",
            asked.id,
            asked.library
        );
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
