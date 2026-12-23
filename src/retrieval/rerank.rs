//! The optional cross-encoder pass over the best-ranked snippets. It only ever improves an order:
//! off, slow, overloaded or answering nonsense, it leaves the order as it was.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use context9_core::ContextSnippet;
use laravel::http::client;
use serde::Deserialize;
use serde_json::json;

use super::rank::Ranked;
use crate::config::rerank::Rerank;

/// What of a snippet the cross-encoder reads, at most.
const MAX_TEXT_CHARS: usize = 2000;

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// A place among the `RERANK_MAX_IN_FLIGHT` calls, given back when dropped.
struct Slot;

impl Slot {
    fn take(max: usize) -> Option<Slot> {
        IN_FLIGHT
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |running| {
                (running < max).then_some(running + 1)
            })
            .ok()
            .map(|_| Slot)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Deserialize)]
struct Scored {
    index: usize,
    score: Option<f64>,
}

/// `ranked` with its first `RERANK_TOP_N` entries in the order the reranker scores them for
/// `query`, the rest after them as they were. Never fails: unless enabled, with no slot free, and
/// on any failed or malformed answer, `ranked` comes back unchanged.
pub async fn rerank(query: &str, mut ranked: Vec<Ranked>) -> Vec<Ranked> {
    let config = Rerank::current();
    let top = config.top_n.min(ranked.len());
    if !config.enabled || top < 2 {
        return ranked;
    }
    let Some(_slot) = Slot::take(config.max_in_flight) else {
        return ranked;
    };
    let texts: Vec<String> = ranked[..top].iter().map(|entry| text(&entry.snippet)).collect();
    let Some(order) = order(&config, query, &texts).await else {
        return ranked;
    };
    let mut head: Vec<Option<Ranked>> = ranked.drain(..top).map(Some).collect();
    let mut reordered: Vec<Ranked> = order.into_iter().filter_map(|index| head[index].take()).collect();
    reordered.append(&mut ranked);
    reordered
}

fn text(snippet: &ContextSnippet) -> String {
    [&snippet.title, &snippet.description, &snippet.content]
        .iter()
        .filter(|part| !part.is_empty())
        .map(|part| part.as_str())
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(MAX_TEXT_CHARS)
        .collect()
}

/// The indexes of `texts`, best first, when the answer scores each of them exactly once.
async fn order(config: &Rerank, query: &str, texts: &[String]) -> Option<Vec<usize>> {
    let url = format!("{}/rerank", config.url.trim_end_matches('/'));
    let response = client::post(&url)
        .json(json!({ "query": query, "texts": texts, "truncate": true }))
        .timeout(Duration::from_millis(config.timeout_ms))
        .ensure_successful()
        .await
        .ok()?;
    let scored: Vec<Scored> = response.json().ok()?;
    let mut seen = vec![false; texts.len()];
    let mut order = Vec::with_capacity(texts.len());
    for Scored { index, score } in scored {
        let score = score.filter(|score| score.is_finite())?;
        if std::mem::replace(seen.get_mut(index)?, true) {
            return None;
        }
        order.push((index, score));
    }
    if order.len() != texts.len() {
        return None;
    }
    order.sort_by(|a, b| b.1.total_cmp(&a.1));
    Some(order.into_iter().map(|(index, _)| index).collect())
}
