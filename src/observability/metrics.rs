//! In-process counters, kept since the process started.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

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

/// Observations over [`EMBED_BUCKETS`]; each bucket counts those at or under its bound, as
/// Prometheus reads them, and `count` is the `+Inf` bucket.
#[derive(Default)]
pub struct Histogram {
    buckets: [AtomicU64; EMBED_BUCKETS.len()],
    count: AtomicU64,
    sum_micros: AtomicU64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub buckets: [u64; EMBED_BUCKETS.len()],
    pub count: u64,
    pub sum_seconds: f64,
}

impl Histogram {
    pub const fn new() -> Self {
        Self {
            buckets: [const { AtomicU64::new(0) }; EMBED_BUCKETS.len()],
            count: AtomicU64::new(0),
            sum_micros: AtomicU64::new(0),
        }
    }

    pub fn observe(&self, elapsed: Duration) {
        let seconds = elapsed.as_secs_f64();
        for (bucket, bound) in self.buckets.iter().zip(EMBED_BUCKETS) {
            if seconds <= bound {
                bucket.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.count.fetch_add(1, Ordering::Relaxed);
        let micros = u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX);
        self.sum_micros.fetch_add(micros, Ordering::Relaxed);
    }

    /// The counts now; read one at a time, so an observation made meanwhile may show in some.
    pub fn snapshot(&self) -> Snapshot {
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
