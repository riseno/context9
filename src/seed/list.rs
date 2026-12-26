//! The committed seed list (`seed/libraries.json`) and the rules it is held to (`seed/README.md`).
//! Nothing here reads a file or the network.

use std::collections::{BTreeMap, HashSet};

use context9_core::LibraryId;
use serde::Deserialize;

use crate::ingest::{license, repo_config};
use crate::ondemand::name;
use crate::ondemand::registry::Registry;

/// Repository names that are never a library. `*` stands for the rest of the name.
pub const EXCLUDED_NAMES: [&str; 5] = ["awesome-*", "*-tutorial", "*-examples", "learn-*", "*-book"];
pub const MIN_STARS: i64 = 1000;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeedList {
    /// The date the list was made.
    pub generated: String,
    /// In priority order.
    pub entries: Vec<Entry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    /// `owner/name` on GitHub, lowercase.
    pub repo: String,
    /// The library's title, where the repository's name would not name it (`laravel/docs`). A
    /// `projectTitle` in the repository's `context9.json` still wins once a run reads it.
    pub title: Option<String>,
    pub registries: Vec<Ranked>,
    pub docs_url: Option<String>,
    /// SPDX identifier.
    pub license: String,
    pub stars: i64,
    pub note: Option<String>,
}

impl Entry {
    /// The registry that ranks it highest, which its quota counts; equal ranks: the one named first.
    pub fn registry(&self) -> Option<Registry> {
        self.registries
            .iter()
            .min_by_key(|ranked| ranked.rank)
            .map(|ranked| ranked.registry)
    }
}

/// A package the repository publishes, and its place in that registry's popularity ranking (from 1).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ranked {
    pub registry: Registry,
    pub name: String,
    pub rank: u32,
}

/// How many entries the list holds, and at most how many each registry gives it (absent: none).
pub struct Expect {
    pub total: usize,
    pub quotas: BTreeMap<Registry, usize>,
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    /// The file is not a seed list.
    Invalid(String),
    Duplicate(String),
    BadRepo(String),
    UnknownLicense {
        repo: String,
        license: String,
    },
    Excluded {
        repo: String,
        pattern: &'static str,
    },
    NoRegistry(String),
    TooFewStars {
        repo: String,
        stars: i64,
    },
    BadDocsUrl {
        repo: String,
        url: String,
    },
    OverQuota {
        registry: Registry,
        quota: usize,
        found: usize,
    },
    Count {
        expected: usize,
        found: usize,
    },
}

pub fn parse(json: &[u8]) -> Result<SeedList, Vec<Problem>> {
    serde_json::from_slice(json).map_err(|error| vec![Problem::Invalid(error.to_string())])
}

/// Every rule the list breaks: the count, then each entry's in list order, then the quotas.
pub fn check(list: &SeedList, expect: Expect) -> Vec<Problem> {
    let mut problems = Vec::new();
    if list.entries.len() != expect.total {
        problems.push(Problem::Count {
            expected: expect.total,
            found: list.entries.len(),
        });
    }
    let mut seen = HashSet::new();
    let mut counts: BTreeMap<Registry, usize> = BTreeMap::new();
    for entry in &list.entries {
        let repo = || entry.repo.clone();
        let lower = entry.repo.to_ascii_lowercase();
        let key = lower.strip_suffix(".git").unwrap_or(&lower).to_owned();
        let repo_name = key.rsplit('/').next().unwrap_or_default();
        if let Some(pattern) = excluded(repo_name) {
            problems.push(Problem::Excluded { repo: repo(), pattern });
        }
        if !seen.insert(key) {
            problems.push(Problem::Duplicate(repo()));
        }
        if !is_repo(&entry.repo) {
            problems.push(Problem::BadRepo(repo()));
        }
        if license::known(&entry.license).is_none() {
            problems.push(Problem::UnknownLicense {
                repo: repo(),
                license: entry.license.clone(),
            });
        }
        let unranked = |ranked: &Ranked| ranked.name.is_empty() || ranked.rank == 0;
        if entry.registries.is_empty() || entry.registries.iter().any(unranked) {
            problems.push(Problem::NoRegistry(repo()));
        }
        if entry.stars < MIN_STARS {
            problems.push(Problem::TooFewStars {
                repo: repo(),
                stars: entry.stars,
            });
        }
        if let Some(url) = &entry.docs_url
            && repo_config::docs_url(url).is_none()
        {
            problems.push(Problem::BadDocsUrl {
                repo: repo(),
                url: url.clone(),
            });
        }
        if let Some(registry) = entry.registry() {
            *counts.entry(registry).or_default() += 1;
        }
    }
    for (registry, found) in counts {
        let quota = expect.quotas.get(&registry).copied().unwrap_or(0);
        if found > quota {
            problems.push(Problem::OverQuota { registry, quota, found });
        }
    }
    problems
}

/// Whether `repo` is the lowercase `owner/name` of a GitHub library's ID.
fn is_repo(repo: &str) -> bool {
    let slug = format!("/{repo}");
    slug.parse::<LibraryId>()
        .is_ok_and(|id| id.slug() == slug && name::github_repo(&id).is_some())
}

/// The pattern of [`EXCLUDED_NAMES`] the lowercase repository name matches.
fn excluded(name: &str) -> Option<&'static str> {
    EXCLUDED_NAMES
        .into_iter()
        .find(|pattern| match pattern.strip_suffix('*') {
            Some(prefix) => name.starts_with(prefix),
            None => name.ends_with(pattern.trim_start_matches('*')),
        })
}
