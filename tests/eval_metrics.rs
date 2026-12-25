use app::eval::metrics::{self, Judged, Summary};
use app::eval::question::{self, Expected, Kind, Question, Split};
use context9_core::ContextSnippet;

fn question(kind: Kind, expect: &[(&str, Option<&str>)]) -> Question {
    Question {
        id: "demo-topic-1".into(),
        library: "/acme/demo".into(),
        query: "How do I sign a value with a salt?".into(),
        kind,
        language: None,
        version: None,
        expect: expect
            .iter()
            .map(|(path, heading)| Expected {
                path: (*path).into(),
                heading: heading.map(str::to_owned),
            })
            .collect(),
    }
}

fn snippet(source_file: &str, title: &str, token_count: i64) -> ContextSnippet {
    ContextSnippet {
        kind: "info".into(),
        title: title.into(),
        description: String::new(),
        language: None,
        code: None,
        content: format!("{title} in {source_file}"),
        source_url: "https://example.com".into(),
        token_count,
        page_title: None,
        source_file: source_file.into(),
    }
}

#[test]
fn first_hit_rank_and_recall() {
    let asked = question(Kind::Howto, &[("a.md", Some("Salt")), ("b.md", None)]);
    let answer = [snippet("c.md", "Other", 10), snippet("b.md", "Anything", 10)];

    let judged = metrics::judge(&asked, &answer, 5);

    assert_eq!(judged.rank_of_first_hit, Some(2));
    assert_eq!((judged.found, judged.expected), (1, 2));
}

#[test]
fn heading_match_ignores_case_and_needs_the_path() {
    let asked = question(Kind::Howto, &[("a.md", Some("salt"))]);

    let here = metrics::judge(&asked, &[snippet("a.md", "The Salt", 10)], 0);
    let elsewhere = metrics::judge(&asked, &[snippet("other.md", "The Salt", 10)], 0);

    assert_eq!(here.rank_of_first_hit, Some(1));
    assert_eq!(elsewhere.rank_of_first_hit, None);
}

#[test]
fn waste_counts_tokens_outside_expected_sections() {
    let asked = question(Kind::Howto, &[("a.md", None)]);

    let judged = metrics::judge(&asked, &[snippet("a.md", "One", 100), snippet("b.md", "Two", 300)], 0);

    assert_eq!((judged.relevant_tokens, judged.tokens), (100, 400));
    assert_eq!(Summary::from(&[judged][..]).token_waste, 0.75);
}

#[test]
fn duplicates_are_counted_once_per_repeat() {
    let asked = question(Kind::Howto, &[("a.md", None)]);
    let answer = [
        snippet("a.md", "Salt", 50),
        snippet("a.md", "Salt", 50),
        snippet("a.md", "Salt", 50),
    ];

    assert_eq!(metrics::judge(&asked, &answer, 0).duplicate_tokens, 100);
}

#[test]
fn history_share_skips_version_questions() {
    let answer = [
        snippet("CHANGES.rst", "Version 2.0", 40),
        snippet("docs/a.md", "Salt", 60),
    ];

    let howto = metrics::judge(&question(Kind::Howto, &[("docs/a.md", None)]), &answer, 0);
    let version = metrics::judge(&question(Kind::Version, &[("CHANGES.rst", None)]), &answer, 0);

    assert_eq!(howto.history_tokens, 40);
    assert_eq!(Summary::from(&[howto.clone()][..]).history_token_share, 0.4);
    assert_eq!(Summary::from(&[version.clone()][..]).history_token_share, 0.0);
    assert_eq!(Summary::from(&[howto, version][..]).history_token_share, 0.4);
}

#[test]
fn mrr_is_zero_for_a_miss_and_one_over_rank_otherwise() {
    let asked = question(Kind::Howto, &[("a.md", None)]);
    let miss = metrics::judge(&asked, &[snippet("b.md", "Other", 10)], 0);
    let fourth = metrics::judge(
        &asked,
        &[
            snippet("b.md", "One", 10),
            snippet("b.md", "Two", 10),
            snippet("b.md", "Three", 10),
            snippet("a.md", "Four", 10),
        ],
        0,
    );

    assert_eq!(Summary::from(&[miss.clone()][..]).mrr, 0.0);
    assert_eq!(Summary::from(&[fourth.clone()][..]).mrr, 0.25);
    let both = Summary::from(&[miss, fourth][..]);
    assert_eq!(both.mrr, 0.125);
    assert_eq!((both.hit_at_3, both.hit_at_5), (0.0, 0.5));
}

#[test]
fn summary_of_nothing_is_zero_not_nan() {
    let empty = Summary::from(&[][..]);
    let blank = Summary::from(&[Judged::default()][..]);

    for summary in [empty, blank] {
        let values = [
            summary.hit_at_1,
            summary.hit_at_10,
            summary.recall_at_5,
            summary.mrr,
            summary.token_waste,
            summary.duplicate_token_share,
            summary.history_token_share,
            summary.p50_ms,
            summary.p95_ms,
        ];
        assert!(values.iter().all(|value| *value == 0.0), "{values:?}");
    }
}

#[test]
fn split_is_stable() {
    assert_eq!(
        question::split("itsdangerous-salt-1"),
        question::split("itsdangerous-salt-1")
    );
    let holdout = (0..1000)
        .filter(|n| question::split(&format!("library-topic-{n}")) == Split::Holdout)
        .count();
    assert!((150..=250).contains(&holdout), "{holdout}");
}

#[test]
fn code_coverage_is_expected_code_in_the_first_ten_of_api_and_howto_answers() {
    let code = |source_file: &str, title: &str| ContextSnippet {
        kind: "code".into(),
        ..snippet(source_file, title, 10)
    };
    let howto = question(Kind::Howto, &[("a.md", Some("Salt"))]);
    let prose_only = metrics::judge(&howto, &[snippet("a.md", "Salt", 10)], 0);
    let other_code = metrics::judge(&howto, &[code("b.md", "Salt"), snippet("a.md", "Salt", 10)], 0);
    let second = metrics::judge(&howto, &[snippet("a.md", "Salt", 10), code("a.md", "Salt")], 0);
    let mut eleven: Vec<ContextSnippet> = (0..10).map(|n| snippet("b.md", &format!("Other {n}"), 10)).collect();
    eleven.push(code("a.md", "Salt"));
    let eleventh = metrics::judge(&howto, &eleven, 0);
    let concept = metrics::judge(
        &question(Kind::Concept, &[("a.md", Some("Salt"))]),
        &[code("a.md", "Salt")],
        0,
    );

    let ranks = [&prose_only, &other_code, &second, &eleventh, &concept].map(|judged| judged.rank_of_first_code);
    assert_eq!(ranks, [None, None, Some(2), Some(11), Some(1)]);
    assert!(second.needs_code && !concept.needs_code);
    let summary = Summary::from(&[prose_only, other_code, second, eleventh, concept.clone()][..]);
    assert_eq!(summary.code_at_10, 0.25, "one of the four howto answers");
    assert_eq!(Summary::from(&[concept][..]).code_at_10, 0.0);
}

#[test]
fn answer_tokens_are_a_mean_and_a_nearest_rank_p95() {
    let judged: Vec<Judged> = (1..=20)
        .map(|tokens| Judged {
            answer_tokens: tokens * 10,
            ..Judged::default()
        })
        .collect();

    let summary = Summary::from(&judged[..]);

    assert_eq!((summary.answer_tokens, summary.answer_tokens_p95), (105.0, 190.0));
}
