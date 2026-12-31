//! The libraries an operator indexes ahead of anyone asking.

pub mod discover;
pub mod list;
pub(crate) mod queue;
pub mod rankings;

use async_trait::async_trait;
use laravel::container::singleton;
use laravel::task;
use laravel::time::ToSpan;

/// How `library:seed` waits for room in the indexing queue before it counts again.
#[async_trait]
pub trait Throttle: Send + Sync {
    async fn wait(&self);
}

pub struct Poll;

#[async_trait]
impl Throttle for Poll {
    async fn wait(&self) {
        task::sleep(15.seconds()).await;
    }
}

#[singleton(as = dyn Throttle)]
async fn poll() -> laravel::Result<Poll> {
    Ok(Poll)
}
