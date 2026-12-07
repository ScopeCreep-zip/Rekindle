//! Delivery of a connection's inbound transfers to its router.
//!
//! The Data lane puts every step of every inbound transfer on one channel
//! (`BulkDataSignal`). Here each stream's steps are handed to a task of
//! that stream's own, in the order they came, so a router slow to return
//! from one stream's chunk delays that stream alone: the others' chunks
//! and ends are delivered meanwhile. A stream's task serves every transfer
//! the stream carries in the session, one after another, so a transfer's
//! end is told before the next transfer's first chunk. A transfer
//! suspended on one stream and continued on another is told by two
//! tasks, which are not ordered against each other: the router may be
//! given the first continued chunk while its `on_bulk_suspended` for the
//! old stream has not returned. A chunk's transfer id and index say where
//! it belongs; a transfer continued on the stream it was suspended on is
//! told in order.
//!
//! Nothing here is bounded by a queue's depth, and nothing waits on one:
//! a chunk is held against its sender's credit until the router has
//! dropped its buffer, and an end against the transfers the session takes
//! (`stream::flow_control`), so what waits for a slow router is what the
//! peer was granted and no more.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Deliver `signals` to `router` until the Data lane ends.
pub(crate) async fn run(mut signals: mpsc::UnboundedReceiver<BulkDataSignal>, router: Arc<dyn FrameRouter>, info: ConnectionInfo) {
    let mut streams: HashMap<u8, mpsc::UnboundedSender<BulkDataSignal>> = HashMap::new();
    while let Some(signal) = signals.recv().await {
        let stream_id = signal.stream_id();
        let stream = streams.entry(stream_id).or_insert_with(|| {
            let (steps, taken) = mpsc::unbounded_channel();
            tokio::spawn(deliver_stream(taken, Arc::clone(&router), info.clone()));
            steps
        });
        if stream.send(signal).is_err() {
            // Its task ended inside the router (a panic there). What the
            // signal held is released with it; the stream's next step
            // starts a task anew.
            tracing::error!(conn_id = info.conn_id, stream_id, "inbound transfer: the stream's delivery task has ended; step dropped");
            streams.remove(&stream_id);
        }
    }
}

/// Tell `router` each of one stream's steps, in order. A chunk's buffer is
/// the router's from its call, let go when the router drops it; an end is
/// let go when the router has been told.
async fn deliver_stream(mut steps: mpsc::UnboundedReceiver<BulkDataSignal>, router: Arc<dyn FrameRouter>, info: ConnectionInfo) {
    while let Some(step) = steps.recv().await {
        match step {
            BulkDataSignal::Chunk { stream_id, transfer_id, chunk_index, data, .. } => {
                router.on_bulk_chunk(&info, stream_id, transfer_id, chunk_index, data);
            }
            BulkDataSignal::Suspended { stream_id, transfer_id, held } => {
                router.on_bulk_suspended(&info, stream_id, transfer_id, held);
            }
            BulkDataSignal::Complete { stream_id, transfer_id, total_bytes, total_chunks, end } => {
                router.on_bulk_complete(&info, stream_id, transfer_id, total_bytes, total_chunks);
                drop(end);
            }
            BulkDataSignal::Failed { stream_id, transfer_id, reason, end } => {
                router.on_bulk_failed(&info, stream_id, transfer_id, reason);
                drop(end);
            }
        }
    }
}
