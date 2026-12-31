use std::collections::HashSet;

use context9_core::ContextSnippet;
use serde::{Deserialize, Serialize};

use crate::eval::question::{Kind, Question};
use crate::ingest::select;

/// How far down an answer recall looks.
const RECALL_DEPTH: usize = 5;
/// How far down an answer code coverage looks.
const CODE_DEPTH: usize = 10;

/// One question's answer, judged against its expected sections.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Judged {
    /// 1-based position of the first snippet that meets an expectation.
    pub rank_of_first_hit: Option<usize>,
    /// 1-based position of the first code snippet that meets an expectation.
    #[serde(default)]
    pub rank_of_first_code: Option<usize>,
    /// The question asks for a code block (`api` or `howto`).
    #[serde(default)]
    pub needs_code: bool,
    /// Expectations met within the first five snippets.
    pub found: usize,
    pub expected: usize,
    pub tokens: i64,
    /// Tokens of snippets that meet an expectation.
    pub relevant_tokens: i64,
    /// Tokens of snippets whose section (`source_file`, title) came earlier in the answer.
    pub duplicate_tokens: i64,
    /// Tokens of release-history snippets ([`select::is_history`]).
    pub history_tokens: i64,
    /// The question asks about versions, so history is what it wants.
    pub asks_version: bool,
    pub latency_ms: u64,
    /// The tokens of the whole text answer as rendered, headings and fences included.
    #[serde(default)]
    pub answer_tokens: u64,
}

pub fn judge(question: &Question, answer: &[ContextSnippet], latency_ms: u64) -> Judged {
    let meets = |snippet: &ContextSnippet| {
        question
            .expect
            .iter()
            .any(|expected| expected.is_met_by(&snippet.source_file, &snippet.title))
    };
    let top = &answer[..answer.len().min(RECALL_DEPTH)];
    let mut sections = HashSet::new();
    let mut judged = Judged {
        rank_of_first_hit: answer.iter().position(meets).map(|index| index + 1),
        rank_of_first_code: answer
            .iter()
            .position(|snippet| snippet.kind == "code" && meets(snippet))
            .map(|index| index + 1),
        needs_code: matches!(question.kind, Kind::Api | Kind::Howto),
        found: question
            .expect
            .iter()
            .filter(|expected| {
                top.iter()
                    .any(|snippet| expected.is_met_by(&snippet.source_file, &snippet.title))
            })
            .count(),
        expected: question.expect.len(),
        asks_version: question.kind == Kind::Version,
        latency_ms,
        ..Judged::default()
    };
    for snippet in answer {
        judged.tokens += snippet.token_count;
        if meets(snippet) {
            judged.relevant_tokens += snippet.token_count;
        }
        if !sections.insert((snippet.source_file.as_str(), snippet.title.as_str())) {
            judged.duplicate_tokens += snippet.token_count;
        }
        if select::is_history(&snippet.source_file) {
            judged.history_tokens += snippet.token_count;
        }
    }
    judged
}

/// The judged questions' means; shares are of all their tokens. Zero, never `NaN`, when empty.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub questions: usize,
    pub hit_at_1: f64,
    pub hit_at_3: f64,
    pub hit_at_5: f64,
    pub hit_at_10: f64,
    pub recall_at_5: f64,
    pub mrr: f64,
    /// Of the questions that need code, the share with a code snippet of an expected section among
    /// the first ten.
    #[serde(default)]
    pub code_at_10: f64,
    /// The share of answer tokens outside the expected sections.
    pub token_waste: f64,
    pub duplicate_token_share: f64,
    /// Over the questions that do not ask about versions.
    pub history_token_share: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    #[serde(default)]
    pub answer_tokens: f64,
    #[serde(default)]
    pub answer_tokens_p95: f64,
}

impl From<&[Judged]> for Summary {
    fn from(judged: &[Judged]) -> Summary {
        let count = judged.len() as f64;
        let hit_at = |k: usize| {
            let hits = judged
                .iter()
                .filter(|one| one.rank_of_first_hit.is_some_and(|rank| rank <= k));
            ratio(hits.count() as f64, count)
        };
        let sum = |value: fn(&Judged) -> i64| judged.iter().map(value).sum::<i64>() as f64;
        let ordinary = judged.iter().filter(|one| !one.asks_version);
        let (history, ordinary_tokens) = ordinary.fold((0, 0), |(history, tokens), one| {
            (history + one.history_tokens, tokens + one.tokens)
        });
        let needs_code: Vec<&Judged> = judged.iter().filter(|one| one.needs_code).collect();
        let code_hits = needs_code
            .iter()
            .filter(|one| one.rank_of_first_code.is_some_and(|rank| rank <= CODE_DEPTH));
        let mut latencies: Vec<u64> = judged.iter().map(|one| one.latency_ms).collect();
        latencies.sort_unstable();
        let mut answers: Vec<u64> = judged.iter().map(|one| one.answer_tokens).collect();
        answers.sort_unstable();
        Summary {
            questions: judged.len(),
            hit_at_1: hit_at(1),
            hit_at_3: hit_at(3),
            hit_at_5: hit_at(5),
            hit_at_10: hit_at(10),
            recall_at_5: ratio(
                judged
                    .iter()
                    .map(|one| ratio(one.found as f64, one.expected as f64))
                    .sum(),
                count,
            ),
            mrr: ratio(
                judged
                    .iter()
                    .filter_map(|one| one.rank_of_first_hit)
                    .map(|rank| 1.0 / rank as f64)
                    .sum(),
                count,
            ),
            code_at_10: ratio(code_hits.count() as f64, needs_code.len() as f64),
            token_waste: ratio(sum(|one| one.tokens - one.relevant_tokens), sum(|one| one.tokens)),
            duplicate_token_share: ratio(sum(|one| one.duplicate_tokens), sum(|one| one.tokens)),
            history_token_share: ratio(history as f64, ordinary_tokens as f64),
            p50_ms: percentile(&latencies, 50),
            p95_ms: percentile(&latencies, 95),
            answer_tokens: ratio(answers.iter().sum::<u64>() as f64, count),
            answer_tokens_p95: percentile(&answers, 95),
        }
    }
}

fn ratio(part: f64, whole: f64) -> f64 {
    if whole == 0.0 { 0.0 } else { part / whole }
}

/// The nearest-rank percentile.
fn percentile(sorted: &[u64], percent: usize) -> f64 {
    match sorted.len() {
        0 => 0.0,
        len => sorted[(len * percent).div_ceil(100).clamp(1, len) - 1] as f64,
    }
}
