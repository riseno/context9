use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::time::Instant;

use laravel::db;
use laravel::model::update;
use serde::{Deserialize, Serialize};

use crate::config::retrieval::Retrieval;
use crate::eval::metrics::{self, Judged, Summary};
use crate::eval::question::{self, Expected, Kind, Question, Split};
use crate::models::Library;
use crate::retrieval::{self, ContextOutcome, ContextRequest};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub summary: Summary,
    pub by_library: BTreeMap<String, Summary>,
    pub by_kind: BTreeMap<String, Summary>,
    pub by_split: BTreeMap<String, Summary>,
    /// Questions not scored, as no expected section is in the index: a gap of the index, never a
    /// ranking miss (`eval:check` names the cause).
    pub unindexed: Vec<String>,
    /// Questions whose query failed, each with its error, scored as misses.
    #[serde(default)]
    pub failed: Vec<String>,
    pub questions: Vec<QuestionResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuestionResult {
    pub id: String,
    pub library: String,
    pub kind: Kind,
    pub split: Split,
    pub judged: Judged,
    /// The answer's snippets, in order.
    pub returned: Vec<Returned>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Returned {
    pub source_file: String,
    pub title: String,
    /// `code` or `info`.
    #[serde(default)]
    pub kind: String,
}

/// Asks every question of its library, as `query-docs` would, and judges the answers against the
/// expected sections the index holds, ranked by `tuning`. A library with nothing served answers
/// nothing, and so does a query that fails.
pub async fn run(questions: &[Question], budget: u32, tuning: &Retrieval) -> laravel::Result<Report> {
    let mut indexes = HashMap::new();
    let mut report = Report::default();
    for question in questions {
        if !indexes.contains_key(question.library.as_str()) {
            indexes.insert(question.library.as_str(), Index::of(&question.library).await?);
        }
        let index = &indexes[question.library.as_str()];
        let expect: Vec<Expected> = question
            .expect
            .iter()
            .filter(|expected| index.problem(expected).is_none())
            .cloned()
            .collect();
        if expect.is_empty() {
            report.unindexed.push(question.id.clone());
            continue;
        }
        let request = ContextRequest {
            library_id: question.library.parse()?,
            query: question.query.clone(),
            language: question.language.clone(),
            version: question.version.clone(),
        };
        let started = Instant::now();
        let answer = match retrieval::query_context_tuned(&request, budget, tuning).await {
            Ok(ContextOutcome::Found(answer)) => answer.snippets,
            Ok(ContextOutcome::NotFound) => Vec::new(),
            Err(error) => {
                report.failed.push(format!("{}: {error}", question.id));
                Vec::new()
            }
        };
        let latency_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let scored = Question {
            expect,
            ..question.clone()
        };
        report.questions.push(QuestionResult {
            id: question.id.clone(),
            library: question.library.clone(),
            kind: question.kind,
            split: question::split(&question.id),
            judged: metrics::judge(&scored, &answer, latency_ms),
            returned: answer
                .iter()
                .map(|snippet| Returned {
                    source_file: snippet.source_file.clone(),
                    title: snippet.title.clone(),
                    kind: snippet.kind.clone(),
                })
                .collect(),
        });
    }
    report.summarize();
    Ok(report)
}

impl Report {
    fn summarize(&mut self) {
        let all: Vec<Judged> = self.questions.iter().map(|result| result.judged.clone()).collect();
        self.summary = Summary::from(&all[..]);
        self.by_library = self.summaries(|result| result.library.clone());
        self.by_kind = self.summaries(|result| result.kind.as_str().to_owned());
        self.by_split = self.summaries(|result| result.split.as_str().to_owned());
    }

    fn summaries(&self, key: impl Fn(&QuestionResult) -> String) -> BTreeMap<String, Summary> {
        let mut groups: BTreeMap<String, Vec<Judged>> = BTreeMap::new();
        for result in &self.questions {
            groups.entry(key(result)).or_default().push(result.judged.clone());
        }
        groups
            .into_iter()
            .map(|(name, judged)| (name, Summary::from(&judged[..])))
            .collect()
    }

    /// The overall, per-split, per-kind and per-library rows, as a Markdown table.
    pub fn markdown(&self) -> String {
        let mut lines = vec![
            "| group | n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms |"
                .to_owned(),
            "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_owned(),
        ];
        let rows = [("all".to_owned(), &self.summary)]
            .into_iter()
            .chain(
                self.by_split
                    .iter()
                    .map(|(name, summary)| (format!("split {name}"), summary)),
            )
            .chain(
                self.by_kind
                    .iter()
                    .map(|(name, summary)| (format!("kind {name}"), summary)),
            )
            .chain(self.by_library.iter().map(|(name, summary)| (name.clone(), summary)));
        for (name, s) in rows {
            lines.push(format!(
                "| {name} | {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.0} | {:.0} |",
                s.questions,
                s.hit_at_1,
                s.hit_at_3,
                s.hit_at_5,
                s.hit_at_10,
                s.recall_at_5,
                s.mrr,
                s.code_at_10,
                s.token_waste,
                s.duplicate_token_share,
                s.history_token_share,
                s.p50_ms,
                s.p95_ms
            ));
        }
        if !self.unindexed.is_empty() {
            lines.push(String::new());
            lines.push(format!(
                "Not scored, nothing expected is indexed: {}",
                self.unindexed.join(", ")
            ));
        }
        if !self.failed.is_empty() {
            lines.push(String::new());
            lines.push(format!("Failed, scored as misses: {}", self.failed.join("; ")));
        }
        lines.join("\n")
    }
}

/// A library asked fewer questions has no score of its own: one question moves it too far.
const SCORED_QUESTIONS: usize = 8;

/// Where hit@5, MRR or code@10 fell by more than `max_drop` against `baseline`: overall, and for
/// every library with at least 8 questions in both; and fewer questions scored than in it, as an
/// index that lost sections leaves its questions unscored rather than missed.
pub fn regressions(report: &Report, baseline: &Report, max_drop: f64) -> Vec<String> {
    let mut found = Vec::new();
    let (now, then) = (report.summary.questions, baseline.summary.questions);
    if now < then {
        found.push(format!("all: {now} questions scored, {then} before"));
    }
    let mut compare = |name: &str, now: &Summary, then: &Summary| {
        for (metric, now, then) in [
            ("hit@5", now.hit_at_5, then.hit_at_5),
            ("MRR", now.mrr, then.mrr),
            ("code@10", now.code_at_10, then.code_at_10),
        ] {
            if then - now > max_drop {
                found.push(format!("{name}: {metric} fell from {then:.3} to {now:.3}"));
            }
        }
    };
    compare("all", &report.summary, &baseline.summary);
    for (library, now) in &report.by_library {
        if let Some(then) = baseline.by_library.get(library)
            && now.questions >= SCORED_QUESTIONS
            && then.questions >= SCORED_QUESTIONS
        {
            compare(library, now, then);
        }
    }
    found
}

/// Stores the MRR out of 100, to one place, of every library with at least 8 questions as its
/// benchmark score, the scale upstream's client reads. Returns how many.
pub async fn record_benchmark(report: &Report) -> laravel::Result<usize> {
    let mut recorded = 0;
    for (slug, summary) in &report.by_library {
        if summary.questions < SCORED_QUESTIONS {
            continue;
        }
        let library = Library::query().filter(Library::slug.eq(slug));
        update!(library {
            benchmark_score: (summary.mrr * 1000.0).round() / 10.0
        })
        .await?;
        recorded += 1;
    }
    Ok(recorded)
}

/// Every question whose library serves nothing, or whose expected section the index lacks: a path
/// that is no document of the default version, or a heading no snippet title of it contains.
pub async fn check(questions: &[Question]) -> laravel::Result<Vec<String>> {
    let mut indexes: HashMap<&str, Index> = HashMap::new();
    let mut failures = Vec::new();
    for question in questions {
        if !indexes.contains_key(question.library.as_str()) {
            indexes.insert(&question.library, Index::of(&question.library).await?);
        }
        let index = &indexes[question.library.as_str()];
        if !index.served {
            failures.push(format!(
                "{}: {} is not an active library with a served default version",
                question.id, question.library
            ));
            continue;
        }
        for expected in &question.expect {
            if let Some(problem) = index.problem(expected) {
                failures.push(format!("{}: {problem}", question.id));
            }
        }
    }
    Ok(failures)
}

/// A corpus library's licence as stored, beside the one `eval/libraries.json` expects.
#[derive(Debug, Deserialize)]
pub struct Licence {
    pub slug: String,
    /// `None` where the repository has no licence file `license::detect` reads, so the host's
    /// licence, if any, is stored and not checked.
    #[serde(rename = "license")]
    pub expected: Option<String>,
    #[serde(skip)]
    pub stored: Option<String>,
}

impl Licence {
    pub fn matches(&self) -> bool {
        self.expected.is_none() || self.expected == self.stored
    }
}

/// Every library of the corpus file with its stored licence (`None` for one not added).
pub async fn licences(corpus: &Path) -> laravel::Result<Vec<Licence>> {
    let mut licences: Vec<Licence> = serde_json::from_slice(&std::fs::read(corpus)?)?;
    for licence in &mut licences {
        licence.stored = Library::first_where(Library::slug.eq(&licence.slug))
            .await?
            .and_then(|library| library.license);
    }
    Ok(licences)
}

/// A library's served default version: each document's path and its snippets' titles.
struct Index {
    served: bool,
    titles: HashMap<String, Vec<String>>,
}

impl Index {
    async fn of(slug: &str) -> laravel::Result<Index> {
        let rows = db::query!(
            "SELECT d.path, s.title
             FROM libraries l
             JOIN library_versions v ON v.library_id = l.id AND v.is_default AND v.generation > 0
             JOIN documents d ON d.library_version_id = v.id AND d.generation = v.generation
             LEFT JOIN snippets s ON s.document_id = d.id
             WHERE l.slug = {slug} AND l.state = 'active'"
        )
        .select()
        .await?;
        let mut titles: HashMap<String, Vec<String>> = HashMap::new();
        for row in &rows {
            let titles = titles.entry(row.try_get("path")?).or_default();
            titles.extend(row.try_get::<Option<String>>("title")?);
        }
        Ok(Index {
            served: !rows.is_empty(),
            titles,
        })
    }

    fn problem(&self, expected: &Expected) -> Option<String> {
        let Some(titles) = self.titles.get(&expected.path) else {
            return Some(format!("{} is not indexed", expected.path));
        };
        let heading = expected.heading.as_deref()?;
        (!titles.iter().any(|title| expected.is_met_by(&expected.path, title)))
            .then(|| format!("no section of {} is titled like `{heading}`", expected.path))
    }
}
