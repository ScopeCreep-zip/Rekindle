pub mod class;
pub mod counters;
pub mod pool;
pub mod resources;
pub mod send;
pub mod recv;
pub mod workers;

pub use class::{Bound, Class, Policy, PolicyError, Share};
pub use pool::{PoolError, PoolShape, PoolStats};
pub use resources::{BulkConfig, BulkError, BulkResources, BulkStats};
pub use workers::Workers;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rekindle_transport_buff::DispatchQueue;
use rekindle_transport_buff::adapters::tokio::TokioWake;

use crate::v4::audit::chain::LinkInput;

/// A bulk chunk the encrypt pool has sealed: its outbound audit link,
/// which the Data lane hands the chains.
pub struct SentChunk {
    pub link: LinkInput,
    /// The chunk's place in the sealing pipeline, kept until its link is
    /// with the audit chains: links reach them in the order workers
    /// finish, so a later chunk's link can arrive while this one is still
    /// on its way, and its sequence is not missing until it has arrived.
    pub sealing: recv::InPipeline,
}

/// Lock-free queue of sealed chunks shared between rayon workers (push)
/// and the Data lane (pop via TokioWake notification).
pub type SentChunkQueue = Arc<DispatchQueue<SentChunk, TokioWake>>;

/// Create a sent-chunk queue and its TokioWake handle. `capacity` is at
/// least what one sender has with the workers at once
/// (`config::Queues::sealed_chunks`), so a sealed chunk always has room.
pub fn new_sent_chunk_queue(capacity: usize) -> (SentChunkQueue, TokioWake) {
    let wake = TokioWake::new();
    let queue = Arc::new(DispatchQueue::new(capacity, wake.clone()));
    (queue, wake)
}

/// Replace `count` with what `next` makes of it; `false`, and `count`
/// unchanged, when `next` makes nothing of what it holds.
///
/// This is `AtomicUsize::try_update` (Rust 1.95). The workspace states a
/// minimum of 1.87 (`clippy.toml`, `rust-version`), which has it only as
/// `fetch_update`, and the toolchain in use deprecates that spelling:
/// neither passes the lint gate, so the loop is written here once. It is
/// replaced by `try_update` when the workspace's minimum reaches 1.95.
pub(crate) fn update(count: &AtomicUsize, mut next: impl FnMut(usize) -> Option<usize>) -> bool {
    let mut current = count.load(Ordering::Acquire);
    while let Some(replacement) = next(current) {
        match count.compare_exchange_weak(current, replacement, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_replaced_only_while_something_is_made_of_it() {
        let count = AtomicUsize::new(2);
        let take_one = |held: usize| held.checked_sub(1);
        assert!(update(&count, take_one));
        assert!(update(&count, take_one));
        assert!(!update(&count, take_one), "nothing is left to take");
        assert_eq!(count.load(Ordering::Acquire), 0);
    }
}
