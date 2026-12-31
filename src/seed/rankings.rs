//! The long list's ranking, ported from `scripts/seed-candidates.py --top`: each registry's
//! packages on ecosyste.ms, merged, mapped to GitHub repositories and interleaved by weight.
//! `tests/fixtures/discover/expected-order.json` holds it to that script's order.

use std::collections::{HashMap, HashSet};
use std::io::{self, BufReader, Read};
use std::sync::LazyLock;

use laravel::http::client;
use laravel::task;
use laravel::time::ToSpan;
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::feeds::{self, Limits};
use crate::ingest::net;

/// A registry's share of the head of the list; in this order, which breaks ties.
pub const WEIGHTS: [(&str, u32); 7] = [
    ("npm", 30),
    ("pypi", 20),
    ("crates", 15),
    ("packagist", 10),
    ("maven", 10),
    ("go", 10),
    ("rubygems", 5),
];

const PER_PAGE: usize = 100;
/// A row is some 140 KB of JSON. The cap holds for the page as sent and as decompressed.
const PAGE_LIMITS: Limits = Limits {
    max_events: PER_PAGE,
    max_bytes: 64 * 1024 * 1024,
    max_seconds: 90,
};

/// `(repository, package, rank)` of one registry, best first.
pub type Rows = Vec<(String, String, u64)>;

/// A package as a ranking names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub name: String,
    pub repository_url: Option<String>,
    pub homepage: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Ranked {
    pub repo: String,
    pub registries: Vec<RegistryRank>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryRank {
    pub registry: String,
    pub name: String,
    pub rank: u64,
}

/// What has been read of one registry's rankings; stored, it resumes at the next page.
// ponytail: it holds every name read, a few MB of JSON at full depth. Keep the pages in a table if
// writing that after each page costs too much.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct PageCursor {
    /// The ranking being read, and the pages of it that were.
    sort: usize,
    page: u32,
    found: Vec<Vec<Candidate>>,
}

impl PageCursor {
    /// Reads the next page of `registry`'s rankings, a second after being asked. `false`, with
    /// nothing read, once each ranking ran out or gave `pages` pages.
    pub async fn read_page(&mut self, registry: &str, pages: u32) -> laravel::Result<bool> {
        // Neither maven nor go publishes download counts.
        let sorts: &[&str] = match registry {
            "maven" | "go" => &["dependent_packages_count"],
            _ => &["dependent_packages_count", "downloads"],
        };
        if self.page >= pages {
            self.next_sort();
        }
        let Some(sort) = sorts.get(self.sort).filter(|_| pages > 0) else {
            return Ok(false);
        };

        task::sleep(1.second()).await;
        let body = fetch_page(registry, sort, self.page + 1).await?;
        let rows = parse_page(&body)?;
        let short = rows.len() < PER_PAGE;
        self.found.resize_with(self.sort + 1, Vec::new);
        self.found[self.sort].extend(rows);
        self.page += 1;
        if short {
            self.next_sort();
        }
        Ok(true)
    }

    fn next_sort(&mut self) {
        self.sort += 1;
        self.page = 0;
    }

    /// Whether a ranking ended before the `pages` pages asked for. Each registry has far more
    /// packages than any depth, so it came back empty or cut off.
    pub fn short(&self, pages: u32) -> bool {
        let asked = pages as usize * PER_PAGE;
        self.found.is_empty() || self.found.iter().any(|ranking| ranking.len() < asked)
    }

    /// `(repository, package, rank)` of what was read, best first, one row per repository.
    pub fn ranked(&self, registry: &str) -> Rows {
        let mut seen = HashSet::new();
        (1..)
            .zip(merge(self.found.clone()))
            .filter_map(|(rank, candidate)| {
                let module = (registry == "go").then(|| format!("https://{}", candidate.name));
                let links = [&candidate.repository_url, &module, &candidate.homepage];
                let repo = links.into_iter().flatten().find_map(|link| github_repo(link))?;
                seen.insert(repo.clone()).then_some((repo, candidate.name, rank))
            })
            .collect()
    }
}

/// One page's JSON, as sent; a page that is not there is an empty one.
async fn fetch_page(registry: &str, sort: &str, page: u32) -> laravel::Result<Vec<u8>> {
    let host = match registry {
        "npm" => "npmjs.org",
        "pypi" => "pypi.org",
        "crates" => "crates.io",
        "packagist" => "packagist.org",
        "maven" => "repo1.maven.org",
        "go" => "proxy.golang.org",
        "rubygems" => "rubygems.org",
        _ => return Err(laravel::Error::msg(format!("no ranking for registry `{registry}`"))),
    };
    let url = format!(
        "https://packages.ecosyste.ms/api/v1/registries/{host}/packages\
         ?sort={sort}&order=desc&per_page={PER_PAGE}&page={page}"
    );
    let request = client::get(url).header("accept-encoding", "gzip").retry(3, 5.seconds());
    feeds::fetch("ecosyste.ms", request, &[404, 410], &PAGE_LIMITS, async |response| {
        if response.status().as_u16() != 200 {
            return Ok(b"[]".to_vec());
        }
        net::body_within(response, PAGE_LIMITS.max_bytes).await
    })
    .await
}

/// The rows of a page, gzip or not. A page is tens of MB, almost all of it fields that are not
/// read, so it is decompressed as it is parsed and never held whole.
fn parse_page(body: &[u8]) -> laravel::Result<Vec<Candidate>> {
    if !body.starts_with(&[0x1f, 0x8b]) {
        return Ok(serde_json::from_slice(body)?);
    }
    // ponytail: a header with no optional fields, which is what web servers send; any other is
    // refused. The trailer's checksum is not checked: a damaged page fails to parse.
    let deflated = match body.get(2..4) {
        Some([8, 0]) => body.get(10..body.len().saturating_sub(8)),
        _ => None,
    }
    .ok_or_else(|| laravel::Error::msg("unreadable gzip header"))?;
    let inflated = Inflate {
        deflated,
        state: InflateState::new_boxed(DataFormat::Raw),
    };
    Ok(serde_json::from_reader(BufReader::new(
        inflated.take(PAGE_LIMITS.max_bytes),
    ))?)
}

/// A raw deflate stream, read a buffer at a time.
struct Inflate<'a> {
    deflated: &'a [u8],
    state: Box<InflateState>,
}

impl Read for Inflate<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            let step = inflate(&mut self.state, self.deflated, buffer, MZFlush::None);
            self.deflated = &self.deflated[step.bytes_consumed..];
            match step.status {
                Ok(status) if step.bytes_written > 0 || status == MZStatus::StreamEnd => {
                    return Ok(step.bytes_written);
                }
                Ok(_) => {}
                Err(error) => {
                    let message = format!("unreadable gzip body: {error:?}");
                    return Err(io::Error::new(io::ErrorKind::InvalidData, message));
                }
            }
        }
    }
}

/// `owner/name` of a GitHub repository link as package metadata writes one.
pub fn github_repo(link: &str) -> Option<String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|//|@)(?:www\.)?github(?:\.com[/:]|:)([A-Za-z0-9][\w.-]*)/([A-Za-z0-9_][\w.-]*)")
            .expect("a valid pattern")
    });
    let found = LINK.captures(link)?;
    let (owner, name) = (&found[1], &found[2]);
    if ["sponsors", "orgs", "users"].contains(&owner.to_lowercase().as_str()) {
        return None;
    }
    let name = name.strip_suffix(".git").unwrap_or(name);
    Some(format!("{owner}/{name}").to_lowercase())
}

/// One ranking of several: each name at its best place in any, in that order.
pub fn merge(rankings: Vec<Vec<Candidate>>) -> Vec<Candidate> {
    let mut best: Vec<(usize, Candidate)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for ranking in rankings {
        for (place, candidate) in ranking.into_iter().enumerate() {
            match index.get(&candidate.name.to_lowercase()) {
                None => {
                    index.insert(candidate.name.to_lowercase(), best.len());
                    best.push((place, candidate));
                }
                // The first ranking's metadata wins; a later one only fills its blanks.
                Some(&at) => {
                    let (old_place, old) = &mut best[at];
                    *old_place = place.min(*old_place);
                    let fill = |old: &mut Option<String>, new: Option<String>| {
                        if old.as_deref().is_none_or(str::is_empty) {
                            *old = new;
                        }
                    };
                    fill(&mut old.repository_url, candidate.repository_url);
                    fill(&mut old.homepage, candidate.homepage);
                }
            }
        }
    }
    best.sort_by_key(|(place, _)| *place);
    best.into_iter().map(|(_, candidate)| candidate).collect()
}

/// The repositories in list order, each with every registry's package and rank for it. A registry
/// (each one of [`WEIGHTS`]) that runs out leaves its places to the others.
pub fn interleave(per_registry: Vec<(&str, Rows)>) -> Vec<Ranked> {
    let mut repos: Vec<((f64, usize), Ranked)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (order, (registry, rows)) in per_registry.into_iter().enumerate() {
        let weight = WEIGHTS
            .iter()
            .find(|(name, _)| *name == registry)
            .expect("a registry of WEIGHTS")
            .1;
        for (place, (repo, name, rank)) in (1u32..).zip(rows) {
            let key = (f64::from(place) / f64::from(weight), order);
            let at = *index.entry(repo.clone()).or_insert_with(|| {
                repos.push((
                    key,
                    Ranked {
                        repo,
                        registries: Vec::new(),
                    },
                ));
                repos.len() - 1
            });
            let (best, ranked) = &mut repos[at];
            if key.0 < best.0 {
                *best = key;
            }
            ranked.registries.push(RegistryRank {
                registry: registry.to_owned(),
                name,
                rank,
            });
        }
    }
    repos.sort_by(|((a, a_order), _), ((b, b_order), _)| a.total_cmp(b).then(a_order.cmp(b_order)));
    repos.into_iter().map(|(_, ranked)| ranked).collect()
}

/// `registry`'s rankings to `pages` pages each, from where `cursor` stopped; see
/// [`PageCursor::ranked`]. A page that fails leaves `cursor` at the one before it.
pub async fn rankings(registry: &str, pages: u32, cursor: &mut PageCursor) -> laravel::Result<Rows> {
    while cursor.read_page(registry, pages).await? {}
    Ok(cursor.ranked(registry))
}
