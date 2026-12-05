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

use std::sync::Arc;

use rekindle_transport_buff::DispatchQueue;
use rekindle_transport_buff::adapters::tokio::TokioWake;

use crate::v4::audit::chain::LinkInput;

/// A bulk chunk the encrypt pool has sealed: its stream, its index, and
/// its outbound audit link. The Data lane chains the link and records which
/// packet (session_seq) carried the chunk, so the peer's STREAM_SACK and
/// STREAM_ACK release it from retention.
pub struct SentChunk {
    pub stream_id: u8,
    pub chunk_index: u32,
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
