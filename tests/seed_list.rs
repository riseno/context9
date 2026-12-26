use std::collections::BTreeMap;

use app::ondemand::registry::Registry;
use app::seed::list::{self, EXCLUDED_NAMES, Expect, Problem, SeedList};

fn load(name: &str) -> SeedList {
    list::parse(&read(&format!("tests/fixtures/seed/{name}.json"))).expect("the fixture parses")
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).expect("the file is readable")
}

fn expect(total: usize, quotas: &[(Registry, usize)]) -> Expect {
    Expect {
        total,
        quotas: BTreeMap::from_iter(quotas.iter().copied()),
    }
}

/// The problems of a fixture whose entries are all npm ones, with room for all of them.
fn problems(name: &str) -> Vec<Problem> {
    let list = load(name);
    let total = list.entries.len();
    list::check(&list, expect(total, &[(Registry::Npm, total)]))
}

#[test]
fn a_good_list_parses() {
    let list = load("ok");
    assert_eq!(list.generated, "2026-12-26");
    let repos: Vec<&str> = list.entries.iter().map(|entry| entry.repo.as_str()).collect();
    assert_eq!(repos, ["acme/widget", "acme/gadget", "acme/sprocket"]);
    let gadget = &list.entries[1];
    assert_eq!(gadget.docs_url.as_deref(), Some("https://gadget.example.com/docs"));
    assert_eq!(gadget.note.as_deref(), Some("kept by hand"));
    assert_eq!(gadget.registries[1].registry, Registry::PyPi);
    assert_eq!(gadget.registries[1].rank, 9);
    let quotas = [(Registry::Npm, 2), (Registry::Crates, 1)];
    assert_eq!(list::check(&list, expect(3, &quotas)), []);
}

#[test]
fn a_file_of_another_shape_does_not_parse() {
    let problems = list::parse(&read("tests/fixtures/seed/bad-shape.json")).unwrap_err();
    assert!(
        matches!(&problems[..], [Problem::Invalid(why)] if why.contains("rank")),
        "{problems:?}"
    );
}

#[test]
fn a_duplicate_repo_is_a_problem() {
    let found = problems("bad-duplicate");
    let duplicates: Vec<&Problem> = found
        .iter()
        .filter(|problem| matches!(problem, Problem::Duplicate(_)))
        .collect();
    assert_eq!(
        duplicates,
        [
            &Problem::Duplicate("Acme/Widget".into()),
            &Problem::Duplicate("acme/widget.git".into())
        ]
    );
}

#[test]
fn a_repo_must_be_owner_slash_name_on_github() {
    let bad = [
        "widget",
        "https://github.com/acme/widget",
        "gitlab.com/acme/widget",
        "Acme/Gizmo",
        "acme/widget.git",
        "acme/-x",
    ];
    assert_eq!(problems("bad-repo"), bad.map(|repo| Problem::BadRepo(repo.into())));
}

#[test]
fn a_licence_context9_does_not_index_is_a_problem() {
    let unknown = Problem::UnknownLicense {
        repo: "acme/widget".into(),
        license: "SSPL-1.0".into(),
    };
    assert_eq!(problems("bad-license"), [unknown]);
}

#[test]
fn awesome_lists_and_tutorials_are_excluded() {
    let excluded = |repo: &str, pattern| Problem::Excluded {
        repo: repo.into(),
        pattern,
    };
    assert_eq!(
        problems("bad-excluded"),
        [
            excluded("acme/awesome-widgets", "awesome-*"),
            excluded("acme/widget-tutorial", "*-tutorial"),
            excluded("acme/widget-examples", "*-examples"),
            excluded("acme/learn-widgets", "learn-*"),
            excluded("acme/widget-book", "*-book"),
        ]
    );
}

#[test]
fn every_entry_names_a_registry_and_a_rank() {
    let found = list::check(&load("bad-no-registry"), expect(3, &[(Registry::Npm, 3)]));
    let repos = ["acme/none", "acme/unranked", "acme/unnamed"];
    assert_eq!(found, repos.map(|repo| Problem::NoRegistry(repo.into())));
}

#[test]
fn a_docs_url_must_pass_repo_config_docs_url() {
    let bad = Problem::BadDocsUrl {
        repo: "acme/widget".into(),
        url: "http://widget.example.com".into(),
    };
    assert_eq!(problems("bad-docs-url"), [bad]);
}

#[test]
fn quotas_are_checked() {
    let list = load("bad-quota");
    assert_eq!(
        list::check(&list, expect(3, &[(Registry::Npm, 1)])),
        [
            Problem::Count { expected: 3, found: 2 },
            Problem::OverQuota {
                registry: Registry::Npm,
                quota: 1,
                found: 2
            },
        ]
    );
}

/// gadget ranks 2 on npm and 9 on PyPI, so it takes an npm slot; a registry without a quota has none.
#[test]
fn a_repo_on_two_registries_counts_for_the_one_that_ranks_it_higher() {
    let over = |registry, found| Problem::OverQuota {
        registry,
        quota: 0,
        found,
    };
    assert_eq!(
        list::check(&load("ok"), expect(3, &[(Registry::PyPi, 3)])),
        [over(Registry::Npm, 2), over(Registry::Crates, 1)]
    );
}

#[test]
fn fewer_than_1000_stars_is_a_problem() {
    let few = Problem::TooFewStars {
        repo: "acme/widget".into(),
        stars: 999,
    };
    assert_eq!(problems("bad-stars"), [few]);
}

#[test]
fn the_readme_names_every_excluded_pattern() {
    let readme = String::from_utf8(read("seed/README.md")).expect("the README is UTF-8");
    for pattern in EXCLUDED_NAMES {
        assert!(
            readme.contains(&format!("`{pattern}`")),
            "{pattern} is not in seed/README.md"
        );
    }
}

#[test]
fn the_committed_list_is_valid() {
    let list = list::parse(&read("seed/libraries.json")).expect("seed/libraries.json parses");
    let quotas = [
        (Registry::Npm, 90),
        (Registry::PyPi, 60),
        (Registry::Crates, 45),
        (Registry::Packagist, 30),
        (Registry::Maven, 30),
        (Registry::Go, 25),
        (Registry::RubyGems, 20),
    ];
    assert_eq!(list::check(&list, expect(300, &quotas)), []);
}

#[test]
fn the_docs_repositories_are_titled_after_their_libraries() {
    let list = list::parse(&read("seed/libraries.json")).expect("the list parses");
    for (repo, title) in [("laravel/docs", "Laravel"), ("nestjs/docs.nestjs.com", "NestJS")] {
        let entry = list.entries.iter().find(|entry| entry.repo == repo).expect(repo);
        assert_eq!(entry.title.as_deref(), Some(title), "{repo}");
    }
}

/// Its site is built from `microsoft/TypeScript-website`, whose licence is not indexed.
#[test]
fn typescript_has_no_docs_site() {
    let list = list::parse(&read("seed/libraries.json")).expect("the list parses");
    let entry = list.entries.iter().find(|entry| entry.repo == "microsoft/typescript");
    assert_eq!(entry.expect("typescript").docs_url, None);
}

#[test]
fn costs_md_shows_the_seed_arithmetic() {
    let costs = include_str!("../docs/COSTS.md");
    let section = costs
        .split_once("\n## The seeded launch corpus\n")
        .expect("COSTS.md lost its seed section")
        .1
        .split("\n## ")
        .next()
        .unwrap();
    for option in ["seed 260, `LIBRARY_CAP=300`", "seed 300, `LIBRARY_CAP=340`"] {
        assert!(section.contains(option), "missing option: {option}");
    }
}
