//! In-process counters, kept since the process started, and `/metrics`' text of them.

use std::collections::BTreeMap;
use std::fmt::{Display, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::ops;

/// The upper bounds, in seconds, of the embed latency buckets: a local server answers in tens of
/// milliseconds, a hosted one in about a second, a CPU batch in up to `EMBEDDINGS_TIMEOUT_SECONDS`.
pub const EMBED_BUCKETS: [f64; 12] = [0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0];

/// Every `ai::embed` call of one kind: its wall time, whether it failed or not, and its failures.
pub struct Embeds {
    pub seconds: Histogram,
    pub failures: AtomicU64,
}

pub static QUERY_EMBEDS: Embeds = Embeds::new();
pub static DOCUMENT_EMBEDS: Embeds = Embeds::new();

impl Embeds {
    const fn new() -> Self {
        Self {
            seconds: Histogram::new(),
            failures: AtomicU64::new(0),
        }
    }

    pub fn record(&self, elapsed: Duration, failed: bool) {
        self.seconds.observe(elapsed);
        if failed {
            self.failures.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The upper bounds, in seconds, of the context phase buckets.
const PHASE_BUCKETS: [f64; 10] = [0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0];

/// A part of answering a context request, in the order it runs.
#[derive(Debug, Clone, Copy)]
pub enum Phase {
    /// Picking the served version, reading and keeping the cached answer, counting the query.
    Cache,
    /// The query embedding.
    Embed,
    /// The ranking query, and its retry after a timeout.
    Sql,
    /// Ordering, packing and rendering the snippets.
    Rank,
}

const PHASE_NAMES: [&str; 4] = ["cache", "embed", "sql", "rank"];
static PHASE_SECONDS: [Histogram<10>; 4] = [const { Histogram::with_bounds(PHASE_BUCKETS) }; 4];

/// How long one context request spent in each [`Phase`] it ran.
pub struct Phases {
    started: Instant,
    spent: [Option<Duration>; 4],
}

impl Phases {
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
            spent: [None; 4],
        }
    }

    /// Adds the time since `since` to `phase`.
    pub fn add(&mut self, phase: Phase, since: Instant) {
        *self.spent[phase as usize].get_or_insert_default() += since.elapsed();
    }

    /// Runs `work` as part of `phase`.
    pub async fn time<T>(&mut self, phase: Phase, work: impl Future<Output = T>) -> T {
        let started = Instant::now();
        let done = work.await;
        self.add(phase, started);
        done
    }

    /// Counts each phase that ran in `context9_context_phase_seconds`.
    pub fn observe(&self) {
        for (histogram, spent) in PHASE_SECONDS.iter().zip(self.spent) {
            if let Some(spent) = spent {
                histogram.observe(spent);
            }
        }
    }

    /// A `Server-Timing` header's value: the time since [`Phases::start`], then each phase that ran,
    /// in milliseconds.
    pub fn server_timing(&self) -> String {
        let millis = |name, spent: Duration| format!("{name};dur={:.1}", spent.as_secs_f64() * 1e3);
        let phases = PHASE_NAMES
            .into_iter()
            .zip(self.spent)
            .filter_map(|(name, spent)| Some(millis(name, spent?)));
        std::iter::once(millis("total", self.started.elapsed()))
            .chain(phases)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Observations over its bounds; each bucket counts those at or under its bound, as
/// Prometheus reads them, and `count` is the `+Inf` bucket.
pub struct Histogram<const N: usize = 12> {
    bounds: [f64; N],
    buckets: [AtomicU64; N],
    count: AtomicU64,
    sum_micros: AtomicU64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot<const N: usize = 12> {
    pub buckets: [u64; N],
    pub count: u64,
    pub sum_seconds: f64,
}

impl Histogram {
    /// Over [`EMBED_BUCKETS`].
    pub const fn new() -> Self {
        Self::with_bounds(EMBED_BUCKETS)
    }
}

impl Default for Histogram {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Histogram<N> {
    const fn with_bounds(bounds: [f64; N]) -> Self {
        Self {
            bounds,
            buckets: [const { AtomicU64::new(0) }; N],
            count: AtomicU64::new(0),
            sum_micros: AtomicU64::new(0),
        }
    }

    pub fn observe(&self, elapsed: Duration) {
        let seconds = elapsed.as_secs_f64();
        for (bucket, bound) in self.buckets.iter().zip(self.bounds) {
            if seconds <= bound {
                bucket.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        self.sum_micros.fetch_add(micros, Ordering::Relaxed);
    }

    /// The counts now; read one at a time, so an observation made meanwhile may show in some.
    pub fn snapshot(&self) -> Snapshot<N> {
        Snapshot {
            buckets: self.buckets.each_ref().map(|bucket| bucket.load(Ordering::Relaxed)),
            count: self.count.load(Ordering::Relaxed),
            sum_seconds: self.sum_micros.load(Ordering::Relaxed) as f64 / 1e6,
        }
    }
}

/// Response cache lookups that found an answer, and those that did not.
pub static CACHE_HIT: AtomicU64 = AtomicU64::new(0);
pub static CACHE_MISS: AtomicU64 = AtomicU64::new(0);

/// Queries answered with their vector (`normal`), and from full text alone as they were shed or
/// their embedding failed (`lexical`).
pub static SHED_NORMAL: AtomicU64 = AtomicU64::new(0);
pub static SHED_LEXICAL: AtomicU64 = AtomicU64::new(0);

/// Requests answered, by route template, caller class and status class: as many entries as the
/// routes have templates, times 2, times 5.
// ponytail: one lock taken by every request, held for a map update; an atomic per route and
// class, built from the route table, if a profile ever shows it.
static REQUESTS: Mutex<BTreeMap<(String, &'static str, &'static str), u64>> = Mutex::new(BTreeMap::new());

/// Counts a request answered `status` on `route`, a route's template or `unmatched`.
pub fn count_request(route: String, keyed: bool, status: u16) {
    let class = if keyed { "keyed" } else { "anonymous" };
    let status = match status {
        ..200 => "1xx",
        200..300 => "2xx",
        300..400 => "3xx",
        400..500 => "4xx",
        _ => "5xx",
    };
    *REQUESTS
        .lock()
        .expect("the request counts")
        .entry((route, class, status))
        .or_default() += 1;
}

/// Every counter, and with the database's `snapshot` every gauge, in Prometheus' text format
/// (`docs/ops/RUNBOOK.md`, "Metrics and alerts"). Labels are route templates and fixed words.
pub fn render(snapshot: Option<&ops::Snapshot>) -> String {
    let mut out = String::new();
    let requests: Vec<_> = REQUESTS
        .lock()
        .expect("the request counts")
        .iter()
        .map(|((route, class, status), count)| {
            (
                format!("route=\"{route}\",class=\"{class}\",status=\"{status}\""),
                *count,
            )
        })
        .collect();
    let load = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
    let kinds = [("query", &QUERY_EMBEDS), ("document", &DOCUMENT_EMBEDS)];
    family(
        &mut out,
        "context9_http_requests_total",
        "counter",
        "Requests answered, by route template (unmatched when none matched), caller class and status class.",
        requests,
    );
    family(
        &mut out,
        "context9_cache_total",
        "counter",
        "Response cache lookups, by whether they found an answer.",
        labelled("result", [("hit", load(&CACHE_HIT)), ("miss", load(&CACHE_MISS))]),
    );
    family(
        &mut out,
        "context9_shed_total",
        "counter",
        "Queries answered with their vector (normal), and from full text alone as they were shed or their embedding failed (lexical).",
        labelled(
            "mode",
            [("normal", load(&SHED_NORMAL)), ("lexical", load(&SHED_LEXICAL))],
        ),
    );
    family::<u64>(
        &mut out,
        "context9_embed_seconds",
        "histogram",
        "The wall time of embedding calls, by kind; /ready's probes are queries.",
        [],
    );
    for (kind, embeds) in kinds {
        series(&mut out, "context9_embed_seconds", "kind", kind, &embeds.seconds);
    }
    family(
        &mut out,
        "context9_embed_failures_total",
        "counter",
        "Embedding calls that failed, by kind.",
        labelled("kind", kinds.map(|(kind, embeds)| (kind, load(&embeds.failures)))),
    );
    family::<u64>(
        &mut out,
        "context9_context_phase_seconds",
        "histogram",
        "The time context requests spent in each phase they ran, over REST and MCP.",
        [],
    );
    for (phase, histogram) in PHASE_NAMES.into_iter().zip(&PHASE_SECONDS) {
        series(&mut out, "context9_context_phase_seconds", "phase", phase, histogram);
    }
    family(
        &mut out,
        "context9_db_up",
        "gauge",
        "Whether the database answered this scrape's queries within 2 seconds; the gauges below need it.",
        one(u8::from(snapshot.is_some())),
    );
    let Some(snapshot) = snapshot else {
        return out;
    };
    let (depth, runs) = (&snapshot.queue_depth, &snapshot.runs);
    let failed = snapshot.failed_last_24h.iter().filter(|run| !run.retried).count();
    family(
        &mut out,
        "context9_queue_depth",
        "gauge",
        "Jobs waiting, by queue.",
        labelled(
            "queue",
            [
                ("indexing", depth.indexing),
                ("ondemand", depth.ondemand),
                ("default", depth.default),
            ],
        ),
    );
    family(
        &mut out,
        "context9_oldest_queued_seconds",
        "gauge",
        "How long the oldest job ready to run has waited.",
        one(snapshot.oldest_queued_seconds),
    );
    family(
        &mut out,
        "context9_runs",
        "gauge",
        "Library versions by where their run stands.",
        labelled(
            "state",
            [
                ("queued", runs.queued),
                ("indexing", runs.indexing),
                ("error", runs.error),
            ],
        ),
    );
    family(
        &mut out,
        "context9_runs_failed_24h",
        "gauge",
        "Runs failed in the last 24 hours, but an on-demand library's first, which its next lookup tries again.",
        one(failed),
    );
    family(
        &mut out,
        "context9_runs_overdue",
        "gauge",
        "Workflow runs whose wake-up, or whose worker's lease, is over 15 minutes past, and running ones without a lease.",
        one(snapshot.overdue_runs),
    );
    family(
        &mut out,
        "context9_github_rate_remaining",
        "gauge",
        "GitHub API calls left this hour, as GitHub last said; none before it answered.",
        snapshot.github_remaining.map(|left| (String::new(), left)),
    );
    family(
        &mut out,
        "context9_pending_reviews",
        "gauge",
        "Submissions waiting for an operator's review.",
        one(snapshot.pending_reviews),
    );
    family(
        &mut out,
        "context9_libraries",
        "gauge",
        "Libraries holding a place, not disallowed, moved or failed on their first run: what LIBRARY_CAP counts.",
        one(snapshot.libraries),
    );
    family(
        &mut out,
        "context9_query_embed_tokens_today",
        "gauge",
        "Tokens query embeddings have spent today (UTC).",
        one(snapshot.query_embed_tokens),
    );
    family(
        &mut out,
        "context9_query_embed_token_budget",
        "gauge",
        "QUERY_EMBED_TOKENS_PER_DAY, past which queries answer from full text; 0 sets no budget.",
        one(snapshot.query_embed_token_budget),
    );
    family(
        &mut out,
        "context9_trust_failures",
        "gauge",
        "Libraries the last daily trust recompute could not score.",
        one(snapshot.trust_failures),
    );
    out
}

/// A metric's `HELP` and `TYPE` lines, then a line per sample: its labels, and its value.
fn family<V: Display>(
    out: &mut String,
    name: &str,
    kind: &str,
    help: &str,
    samples: impl IntoIterator<Item = (String, V)>,
) {
    let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}");
    for (labels, value) in samples {
        let _ = match labels.as_str() {
            "" => writeln!(out, "{name} {value}"),
            labels => writeln!(out, "{name}{{{labels}}} {value}"),
        };
    }
}

/// The bucket, sum and count lines of the `histogram` named `name` and labelled `label="{value}"`.
fn series<const N: usize>(out: &mut String, name: &str, label: &str, value: &str, histogram: &Histogram<N>) {
    let seen = histogram.snapshot();
    let bounds = histogram.bounds.iter().map(f64::to_string).chain(["+Inf".to_owned()]);
    for (bound, count) in bounds.zip(seen.buckets.into_iter().chain([seen.count])) {
        let _ = writeln!(out, "{name}_bucket{{{label}=\"{value}\",le=\"{bound}\"}} {count}");
    }
    let _ = writeln!(out, "{name}_sum{{{label}=\"{value}\"}} {}", seen.sum_seconds);
    let _ = writeln!(out, "{name}_count{{{label}=\"{value}\"}} {}", seen.count);
}

/// One sample per value, labelled `label="{its name}"`.
fn labelled<V, const N: usize>(label: &str, values: [(&str, V); N]) -> [(String, V); N] {
    values.map(|(value, sample)| (format!("{label}=\"{value}\""), sample))
}

/// A sample without labels.
fn one<V>(value: V) -> [(String, V); 1] {
    [(String::new(), value)]
}
