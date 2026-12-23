//! The registry and GitHub answers `scripts/record-resolve.sh` recorded for a name.

use std::path::{Path, PathBuf};

use laravel::http::client::{self, FakeResponse, HttpFake, Request};
use serde::Deserialize;

/// One case of `eval/resolve.json`.
#[derive(Debug, Deserialize)]
pub struct Case {
    pub name: String,
    pub query: String,
    /// The library ID a correct answer names; `None` where no answer is right.
    pub expect: Option<String>,
    pub group: String,
}

/// The numbers `eval/resolve-baseline.json` holds the offline resolution tests to.
#[derive(Debug, Deserialize)]
pub struct Baseline {
    pub rank_top1: usize,
    pub source_correct: usize,
    pub source_wrong: usize,
}

fn eval_file<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("eval").join(name);
    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap()
}

pub fn cases(groups: &[&str]) -> Vec<Case> {
    let cases: Vec<Case> = eval_file("resolve.json");
    cases
        .into_iter()
        .filter(|case| groups.contains(&case.group.as_str()))
        .collect()
}

pub fn baseline() -> Baseline {
    eval_file("resolve-baseline.json")
}

/// A library of `eval/resolve-index.json`, which the ranking cases run against.
#[derive(Debug, Deserialize)]
pub struct Seeded {
    pub slug: String,
    pub title: String,
    pub stars: Option<i64>,
    /// `operator` or `on_demand`.
    pub origin: String,
    pub snippets: i64,
    pub indexed_days_ago: i64,
    /// `operator`, `registry`, `search` or `id`.
    pub found_via: String,
}

pub fn index() -> Vec<Seeded> {
    eval_file("resolve-index.json")
}

fn dir(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/resolve")
        .join(name)
}

/// A recorded answer: its body, or the status the `.status` sibling holds (000, no answer in
/// time, as a 504); a file never recorded is a 404.
fn recorded(path: &Path) -> FakeResponse {
    let status = std::fs::read_to_string(path.with_extension("json.status")).ok();
    match (std::fs::read(path), status.as_deref().map(str::trim)) {
        (Ok(body), None) => client::response().header("content-type", "application/json").body(body),
        (_, Some("000")) => client::response().status(504),
        (_, Some(status)) => client::response().status(status.parse::<u16>().unwrap_or(500)),
        (Err(_), None) => client::response().status(404),
    }
}

/// Answers every registry URL `ondemand::registry` builds for `name`, and every GitHub repository
/// URL, from `tests/fixtures/resolve/<name>/`. Anything else is a 404.
pub fn fake_registries(name: &str) -> HttpFake {
    let dir = dir(name);
    let at = |file: &str| recorded(&dir.join(file));
    let mut http = client::fake()
        .with(&format!("registry.npmjs.org/{name}/latest"), at("npm.json"))
        .with(&format!("pypi.org/pypi/{name}/json"), at("pypi.json"))
        .with(&format!("crates.io/api/v1/crates/{name}"), at("crates.json"))
        .with(&format!("rubygems.org/api/v1/gems/{name}.json"), at("rubygems.json"))
        .with(
            &format!("search.maven.org/solrsearch/select?q=a%3A%22{name}%22*"),
            at("maven.json"),
        );
    if let Ok(path) = std::fs::read_to_string(dir.join("pom.path")) {
        let pom = std::fs::read_to_string(dir.join("pom.xml")).unwrap_or_default();
        http = http.with(&format!("repo1.maven.org/maven2/{}", path.trim()), pom);
    }
    http.with("api.github.com/repos/*", move |request: &Request| {
        let repo = request.url().trim_start_matches("https://api.github.com/repos/");
        recorded(&dir.join(format!("github-{}.json", repo.replace('/', "-").to_lowercase())))
    })
    .with("*", 404)
}
