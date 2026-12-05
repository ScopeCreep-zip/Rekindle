//! A multi-chunk outbound transfer's STREAM_FIN, owed once its chunks are
//! dispatched: BulkSender hands it to the Data lane, which emits it once
//! every chunk has entered the outbound audit chain (`lane/data.rs`). The
//! receive side's completion is `stream::inbound`.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::v4::io::lane_channels::BulkFrame;

/// The STREAM_FIN a transfer on `stream_id` owes.
pub struct PendingFin {
    pub stream_id: u8,
    pub chunk_count: u32,
    pub total_bytes: u64,
    pub content_hash: [u8; 32],
    /// The FIN follows its chunks on the bulk channel.
    pub bulk_wire_tx: crossbeam::channel::Sender<BulkFrame>,
    /// The session_seq of the last payload chunk: the FIN is emitted once
    /// the outbound audit chain has passed it.
    pub last_chunk_seq: u64,
    /// The transfer's stop flag (`bulk::send::InFlight`): a transfer
    /// stopped before its FIN is emitted (cancelled, refused) sends none,
    /// and its registration ends with the FIN or its drop.
    pub stopped: Arc<AtomicBool>,
}
