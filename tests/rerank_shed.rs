mod support;

use std::time::{Duration, Instant};

use app::retrieval::rerank;
use laravel::task;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use support::rerank::{five, titles};
use support::stuck_server;

/// One call at a time to a reranker that never answers. Alone in its binary: the in-flight count
/// is the process's.
fn stuck_one_at_a_time() -> Application {
    app::testing::configure()
        .with_env("RERANK_ENABLED", "true")
        .with_env("RERANK_URL", format!("http://127.0.0.1:{}", stuck_server()))
        .with_env("RERANK_TIMEOUT_MS", "2000")
        .with_env("RERANK_MAX_IN_FLIGHT", "1")
        .create()
}

#[laravel::test(app = stuck_one_at_a_time)]
async fn sheds_under_load(_app: Application) -> laravel::Result<()> {
    let (parked, shed) = task::join!(rerank::rerank("signing", five()), async {
        task::sleep(100.milliseconds()).await;
        let started = Instant::now();
        let reranked = rerank::rerank("signing", five()).await;
        (reranked, started.elapsed())
    });

    let (reranked, waited) = shed;
    assert!(
        waited < Duration::from_millis(200),
        "the second call waited {waited:?}, so it asked the parked reranker"
    );
    assert_eq!(titles(&reranked), ["a", "b", "c", "d", "e"]);
    assert_eq!(titles(&parked), ["a", "b", "c", "d", "e"]);
    Ok(())
}
