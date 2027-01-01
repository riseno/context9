use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use context9_core::format_context;
use context9_core::version::{self, Candidate, Resolution};
use context9_parser::count_tokens;
use laravel::db;
use laravel::model::update;
use serde::{Deserialize, Serialize};

use crate::config::retrieval::Retrieval;
use crate::eval::metrics::{self, Judged, Summary};
use crate::eval::question::{self, Expected, Kind, Question, Split};
use crate::models::{Library, LibraryState, LibraryVersion};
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
        let key = (question.library.as_str(), question.version.as_deref());
        if let Entry::Vacant(slot) = indexes.entry(key) {
            slot.insert(Index::of(key.0, key.1).await?);
        }
        let index = &indexes[&key];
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
        let (answer, note) = match retrieval::query_context_tuned(&request, budget, tuning).await {
            Ok(ContextOutcome::Found(answer)) => (answer.snippets, answer.note),
            Ok(ContextOutcome::NotFound) => Default::default(),
            // No query vector, and nothing found without one: not a miss of the ranking.
            Ok(ContextOutcome::Busy) => {
                report.failed.push(format!("{}: busy, no query vector", question.id));
                Default::default()
            }
            Err(error) => {
                report.failed.push(format!("{}: {error}", question.id));
                Default::default()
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
            judged: Judged {
                answer_tokens: count_tokens(&format_context(&answer, note.as_deref())).into(),
                ..metrics::judge(&scored, &answer, latency_ms)
            },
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
    /// Fills the summaries from the questions.
    pub fn summarize(&mut self) {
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

    /// Drops the questions `keep` refuses, and summarizes the rest.
    pub fn retain(&mut self, keep: impl Fn(&QuestionResult) -> bool) {
        self.questions.retain(keep);
        self.summarize();
    }

    /// The ids of the questions scored here and not in `other`.
    pub fn only_here(&self, other: &Report) -> Vec<&str> {
        let there: HashSet<&str> = other.questions.iter().map(|result| result.id.as_str()).collect();
        self.questions
            .iter()
            .map(|result| result.id.as_str())
            .filter(|id| !there.contains(id))
            .collect()
    }

    /// This report over the questions `other` scored too.
    fn shared_with(&self, other: &Report) -> Report {
        let only_here: HashSet<&str> = self.only_here(other).into_iter().collect();
        let mut shared = Report {
            questions: self
                .questions
                .iter()
                .filter(|result| !only_here.contains(result.id.as_str()))
                .cloned()
                .collect(),
            ..Report::default()
        };
        shared.summarize();
        shared
    }

    /// The overall, per-split, per-kind and per-library rows, as a Markdown table.
    pub fn markdown(&self) -> String {
        let mut lines = vec![
            format!("| group | {COLUMNS} |"),
            format!("| --- |{}", " --- |".repeat(COLUMNS.split('|').count())),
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
        for (name, summary) in rows {
            lines.push(format!("| {name} | {} |", cells(summary)));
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

const COLUMNS: &str = "n | hit@1 | hit@3 | hit@5 | hit@10 | recall@5 | MRR | code@10 | waste | dup | hist | p50 ms | p95 ms | answer tok | answer tok p95";

/// `summary` under [`COLUMNS`].
fn cells(s: &Summary) -> String {
    format!(
        "{} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.0} | {:.0} | {:.0} | {:.0}",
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
        s.p95_ms,
        s.answer_tokens,
        s.answer_tokens_p95
    )
}

/// The `before` and `after` rows of `RESULTS.md`, over the questions both reports scored.
pub fn before_after(baseline: &Report, report: &Report) -> String {
    let mut lines = vec![
        format!("| run | split | {COLUMNS} |"),
        format!("| --- | --- |{}", " --- |".repeat(COLUMNS.split('|').count())),
    ];
    for (run, shared) in [
        ("before", baseline.shared_with(report)),
        ("after", report.shared_with(baseline)),
    ] {
        lines.push(format!("| {run} | all | {} |", cells(&shared.summary)));
        for split in [Split::Tune, Split::Holdout] {
            if let Some(summary) = shared.by_split.get(split.as_str()) {
                lines.push(format!("| {run} | {} | {} |", split.as_str(), cells(summary)));
            }
        }
    }
    lines.join("\n")
}

/// What `--strict` leaves out of the comparison without failing for it.
pub fn strict_notes(report: &Report, baseline: &Report) -> Vec<String> {
    let mut notes = Vec::new();
    let new = report.only_here(baseline);
    if !new.is_empty() {
        notes.push(format!("only_in_new, not compared: {}", new.join(", ")));
    }
    if baseline.shared_with(report).summary.answer_tokens == 0.0 {
        notes.push("answer_tokens not compared: the baseline did not measure it".to_owned());
    }
    notes
}

/// Why `report` does not pass against `baseline`: a comparison that left out a question of the
/// baseline or ran no question, a failed query, a question expecting another number of sections, and
/// every metric that is worse over the questions both scored: overall, per split and per library,
/// however small the difference or the library. `answer_tokens` is not compared with a baseline that
/// did not measure it.
pub fn strict_regressions(report: &Report, baseline: &Report) -> Vec<String> {
    /// Name, value, whether higher is better.
    type Metric = (&'static str, fn(&Summary) -> f64, bool);
    const METRICS: [Metric; 11] = [
        ("hit@1", |s| s.hit_at_1, true),
        ("hit@3", |s| s.hit_at_3, true),
        ("hit@5", |s| s.hit_at_5, true),
        ("hit@10", |s| s.hit_at_10, true),
        ("recall@5", |s| s.recall_at_5, true),
        ("MRR", |s| s.mrr, true),
        ("code@10", |s| s.code_at_10, true),
        ("token waste", |s| s.token_waste, false),
        ("duplicate token share", |s| s.duplicate_token_share, false),
        ("history token share", |s| s.history_token_share, false),
        ("answer_tokens", |s| s.answer_tokens, false),
    ];
    let (now, then) = (report.shared_with(baseline), baseline.shared_with(report));
    let mut found = Vec::new();
    if now.questions.is_empty() {
        found.push("nothing compared: the two reports share no question".to_owned());
    }
    let dropped = baseline.only_here(report);
    if !dropped.is_empty() {
        found.push(format!("only_in_baseline: {}", dropped.join(", ")));
    }
    found.extend(report.failed.iter().map(|failure| format!("failed: {failure}")));
    let expected: HashMap<&str, usize> = then
        .questions
        .iter()
        .map(|result| (result.id.as_str(), result.judged.expected))
        .collect();
    for result in &now.questions {
        let (before, after) = (expected[result.id.as_str()], result.judged.expected);
        if before != after {
            found.push(format!(
                "{}: expected sections changed, {before} before, {after} now",
                result.id
            ));
        }
    }
    let mut compare = |group: &str, now: &Summary, then: &Summary| {
        for (metric, value, higher_is_better) in METRICS {
            let (now, then) = (value(now), value(then));
            if metric == "answer_tokens" && then == 0.0 {
                continue;
            }
            let loss = if higher_is_better { then - now } else { now - then };
            // Above what summing the same numbers in another order moves a mean.
            if loss > 1e-9 {
                found.push(format!("{group}: {metric} worse, {then:.4} before, {now:.4} now"));
            }
        }
    };
    compare("all", &now.summary, &then.summary);
    for (split, summary) in &now.by_split {
        if let Some(then) = then.by_split.get(split) {
            compare(&format!("split {split}"), summary, then);
        }
    }
    for (library, summary) in &now.by_library {
        if let Some(then) = then.by_library.get(library) {
            compare(library, summary, then);
        }
    }
    found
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
/// that is no document of the version the question is answered from, or a heading no snippet title of it contains.
pub async fn check(questions: &[Question]) -> laravel::Result<Vec<String>> {
    let mut indexes: HashMap<(&str, Option<&str>), Index> = HashMap::new();
    let mut failures = Vec::new();
    for question in questions {
        let key = (question.library.as_str(), question.version.as_deref());
        if let Entry::Vacant(slot) = indexes.entry(key) {
            slot.insert(Index::of(key.0, key.1).await?);
        }
        let index = &indexes[&key];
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

/// The served version that answers a question of a library: each document's path and its
/// snippets' titles.
struct Index {
    served: bool,
    titles: HashMap<String, Vec<String>>,
}

impl Index {
    /// `requested` resolves as `query-docs` resolves it, falling back to the default version.
    async fn of(slug: &str, requested: Option<&str>) -> laravel::Result<Index> {
        let library = Library::query()
            .filter(Library::slug.eq(slug) & Library::state.eq(LibraryState::Active))
            .select_column(Library::id);
        let versions = LibraryVersion::query()
            .filter(LibraryVersion::library_id.is_in(library) & LibraryVersion::generation.gt(0))
            .order_by(LibraryVersion::id)
            .get()
            .await?;
        let candidates: Vec<Candidate> = versions
            .iter()
            .map(|version| Candidate {
                label: &version.label,
                is_default: version.is_default,
            })
            .collect();
        let index = match requested {
            Some(requested) => version::resolve(requested, &candidates).map(|resolution| match resolution {
                Resolution::Exact(index) | Resolution::Resolved(index) | Resolution::Fallback(index) => index,
            }),
            None => candidates.iter().position(|candidate| candidate.is_default),
        };
        let id = index.map(|index| i64::try_from(versions[index].id).unwrap_or(i64::MAX));
        let rows = db::query!(
            "SELECT d.path, s.title
             FROM library_versions v
             JOIN documents d ON d.library_version_id = v.id AND d.generation = v.generation
             LEFT JOIN snippets s ON s.document_id = d.id
             WHERE v.id = {id}"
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
