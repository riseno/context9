//! Under load, quality is shed before access (`docs/m5/LOADTEST.md`, "Load shedding"). A cached
//! answer is always served; a query embedding needs one of `SHED_EMBED_PERMITS`, and queries are
//! answered from full text alone while none is free or the recent embeddings are slow; only past
//! `SHED_MAX_INFLIGHT` requests in flight are callers turned away, anonymous ones first. The state
//! is the application's, so each test has its own.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use laravel::container::singleton;
use laravel::context;
use laravel::time::{SignedDuration, Timestamp};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::config::limits::Limits;

/// How long queries stay lexical after the embedder was last seen slow.
const RECOVERY: SignedDuration = SignedDuration::from_secs(30);
/// The query embeddings the p95 is taken over, the latest ones.
const RECENT: usize = 20;
const ANSWERED_LEXICALLY: &str = "answered_lexically";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Queries are answered from full text alone, without embedding them.
    Lexical,
}

/// One query embedding's share of the embedder. Dropping it gives it back, also when the call
/// times out or its request goes away.
pub type EmbedPermit = OwnedSemaphorePermit;

/// A query left unembedded because the embedder is busy or slow.
#[derive(Debug, thiserror::Error)]
#[error("the embedder is busy or slow")]
pub struct Shedding;

/// A request the in-flight gate let in, counted until it is dropped.
pub struct Admitted(Arc<AtomicUsize>);

impl Drop for Admitted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Shed {
    permits: Arc<Semaphore>,
    slow: Duration,
    max_inflight: usize,
    inflight: Arc<AtomicUsize>,
    recent: Mutex<Recent>,
}

#[derive(Default)]
struct Recent {
    embeds: VecDeque<Duration>,
    /// When the p95 was last seen above `SHED_EMBED_P95_MS`, on the app's clock.
    slow_at: Option<Timestamp>,
}

#[singleton]
async fn from_limits() -> laravel::Result<Shed> {
    let limits = Limits::current();
    Ok(Shed {
        permits: Arc::new(Semaphore::new(limits.shed_embed_permits)),
        slow: Duration::from_millis(limits.shed_embed_p95_ms),
        max_inflight: limits.shed_max_inflight,
        inflight: Arc::default(),
        recent: Mutex::default(),
    })
}

/// A permit for one query embedding if one is free; it never waits.
pub async fn embed_permit() -> laravel::Result<Option<EmbedPermit>> {
    let shed = laravel::resolve::<Shed>().await?;
    Ok(Arc::clone(&shed.permits).try_acquire_owned().ok())
}

/// Counts a query embedding's wall time among the latest 20.
pub async fn record_embed(duration: Duration) -> laravel::Result<()> {
    let shed = laravel::resolve::<Shed>().await?;
    let mut recent = shed.recent.lock().expect("the shed");
    if recent.embeds.len() == RECENT {
        recent.embeds.pop_front();
    }
    recent.embeds.push_back(duration);
    Ok(())
}

/// The p95 of the latest query embeddings' wall times: none before the first, the slowest below 20.
pub async fn embed_p95() -> laravel::Result<Option<Duration>> {
    let shed = laravel::resolve::<Shed>().await?;
    Ok(p95(&shed.recent.lock().expect("the shed").embeds))
}

/// Lexical while no permit is free, and for 30 seconds after the p95 was last seen above
/// `SHED_EMBED_P95_MS`, so a slow embedder's mode does not flap; a busy one sheds only the
/// queries that find no permit. Slow embeddings are seen once: the ring starts over, so after
/// the 30 seconds the embedder is tried again, as nothing is embedded while lexical. Below 20
/// embeddings, at startup as after a trip, the p95 is the slowest of them.
pub async fn mode() -> laravel::Result<Mode> {
    let shed = laravel::resolve::<Shed>().await?;
    let now = laravel::now().timestamp();
    let mut recent = shed.recent.lock().expect("the shed");
    if p95(&recent.embeds).is_some_and(|p95| p95 > shed.slow) {
        recent.embeds.clear();
        recent.slow_at = Some(now);
    }
    let slow = recent.slow_at.is_some_and(|at| now.duration_since(at) < RECOVERY);
    Ok(match slow || shed.permits.available_permits() == 0 {
        true => Mode::Lexical,
        false => Mode::Normal,
    })
}

/// Lets a request in unless `SHED_MAX_INFLIGHT` are in flight, or twice that for one with a key.
pub async fn admit(keyed: bool) -> laravel::Result<Option<Admitted>> {
    let shed = laravel::resolve::<Shed>().await?;
    let limit = if keyed {
        2 * shed.max_inflight
    } else {
        shed.max_inflight
    };
    let admitted = shed
        .inflight
        .try_update(Ordering::SeqCst, Ordering::SeqCst, |count| {
            (count < limit).then_some(count + 1)
        })
        .is_ok();
    Ok(admitted.then(|| Admitted(Arc::clone(&shed.inflight))))
}

/// Marks the current request's answer as made by full text alone, for its response's header.
pub fn mark_lexical() {
    context::add_hidden(ANSWERED_LEXICALLY, true);
}

/// Whether the current request's answer was made by full text alone.
pub fn answered_lexically() -> bool {
    context::get_hidden::<bool>(ANSWERED_LEXICALLY).unwrap_or_default()
}

/// The nearest-rank 95th percentile: of 20, the 19th smallest.
fn p95(embeds: &VecDeque<Duration>) -> Option<Duration> {
    let mut sorted: Vec<Duration> = embeds.iter().copied().collect();
    sorted.sort_unstable();
    let rank = (sorted.len() * 95).div_ceil(100);
    sorted.get(rank.checked_sub(1)?).copied()
}
