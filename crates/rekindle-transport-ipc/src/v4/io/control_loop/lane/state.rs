//! Per-lane state structs — the interface contract.
//!
//! Each struct groups exactly the fields its lane's handlers mutate.
//! dispatch/inbound.rs destructures these and passes references to
//! each handler. A handler cannot access state outside its parameter
//! list — the compiler enforces isolation.
//!
//! Shared concerns live in their owning tasks:
//! - `session_state` → `SharedSessionState` (RwLock, Control lane writes)
//! - `recv_next_seq` → `SharedAuditLinks` (audit_merge publishes)
//! - Checkpoint cadence → audit_merge (both directions)
//! - Gap detection → audit_merge (inbound reorder stall)

use std::collections::HashMap;
use std::sync::Arc;

use crate::v4::clock::Instant;

use tokio::sync::mpsc;

use parking_lot::Mutex;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::audit::VerifiedProof;
use crate::v4::config::SessionConfig;
use crate::v4::dedup::cache::{ReceiverCache, SenderCache};
use crate::v4::handlers::channel::pending_requests::PendingRequestTracker;
use crate::v4::handlers::channel::rotate::KeyRotation;
use crate::v4::handlers::channel::subscribe::SubscriptionRegistry;
use crate::v4::io::control_loop::audit_merge::ChainInput;
use crate::v4::io::control_loop::fin::PendingFin;
use crate::v4::io::control_loop::lane::data::DataCommand;
use crate::v4::io::control_loop::shared_state::SharedAuditLinks;
use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::stream::flow_control::{BackpressureState, CreditTracker};
use crate::v4::stream::inbound::InboundTransfers;
use crate::v4::stream::resume::ResumeRegistry;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::outbound::OutboundFrame;

#[cfg(target_os = "linux")]
use crate::v4::streaming::send::OfferedArena;
#[cfg(target_os = "linux")]
use crate::v4::streaming::shared_arena::SharedArena;
#[cfg(target_os = "linux")]
use crate::v4::streaming::sidechannel::SideChannel;

/// Handoff lane: Streaming (0x05) frames.
///
/// An arena has one writer. The arenas this end writes (`offered`) and the
/// peer's it reads (`imported`) are apart, each numbered by its writer in
/// the order it announced them: an ArenaWrite names one of the peer's, a
/// SlotRelease one of ours.
pub struct HandoffState {
    /// The arenas this end writes, by arena id: the peer's SlotRelease
    /// returns their slots, its ArenaAck may refuse them.
    #[cfg(target_os = "linux")]
    pub offered: Vec<OfferedArena>,
    /// The peer's arenas, by arena id, imported at its ArenaSetup: its
    /// ArenaWrite frames are read from them.
    #[cfg(target_os = "linux")]
    pub imported: Vec<Arc<SharedArena>>,
    #[cfg(target_os = "linux")]
    pub sidechannel: Option<Arc<SideChannel>>,
    #[cfg(target_os = "linux")]
    pub pending_arena_fds: Option<(std::os::unix::io::OwnedFd, std::os::unix::io::OwnedFd)>,
    pub conn_id: u64,
}

/// Data lane: Stream (0x02) frames + rerouted Credit/Backpressure.
pub struct DataState {
    /// Every open inbound transfer (`stream::inbound`): the one record of
    /// which streams carry one.
    pub inbound: InboundTransfers,
    pub stream_credits: HashMap<u8, CreditTracker>,
    pub lane_credit_bytes: HashMap<u8, u32>,
    pub backpressure: BackpressureState,
    /// Our outbound chunks not yet acknowledged, `(stream_id, chunk_index)`
    /// to the session_seq of the packet that carried each: STREAM_SACK and
    /// STREAM_ACK release those packets from `retention`.
    pub sent_chunks: HashMap<(u8, u32), u64>,
    /// Our transfers being dispatched, the one record of which streams
    /// carry one outbound: STREAM_NACK stops the refused one.
    pub outbound_in_flight: crate::v4::bulk::send::InFlight,
    pub resume_registry: ResumeRegistry,
    pub sender_cache: SenderCache,
    pub receiver_cache: ReceiverCache,
    /// Inbound chunks and transfer ends for the application's bulk
    /// channel, in the order they happened.
    pub pending_bulk: Vec<BulkDataSignal>,
    /// Our transfers' owed STREAM_FINs, by stream.
    pub pending_fins: HashMap<u8, PendingFin>,
    pub pending_outbound: Vec<OutboundFrame>,
    /// Our retained outbound packets (`audit::retention`): STREAM_SACK
    /// and STREAM_ACK release acknowledged chunks.
    pub retention: Arc<Mutex<RetentionBuffer>>,
    /// The audit chains' current links: STREAM_ACK and resume state carry
    /// the inbound one.
    pub audit_links: Arc<SharedAuditLinks>,
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    pub config: Arc<SessionConfig>,
}

/// Control lane: Channel (0x01) + Datagram (0x03) frames.
pub struct ControlState {
    pub rotation: KeyRotation,
    pub pending_requests: PendingRequestTracker,
    pub subscriptions: SubscriptionRegistry,
    pub send_seq: u64,
    pub last_ping_nonce: Option<u64>,
    pub previous_ping_nonce: Option<u64>,
    pub last_pong_received: Option<Instant>,
    pub heartbeat_miss_count: u32,
    /// The peer's last report (PING, PONG) of its progress: it has chained
    /// every sequence of ours below this.
    pub peer_next_seq: u64,
    /// The sequence below which `retention` has been released.
    pub released_below: u64,
    /// Our retained outbound packets (`audit::retention`).
    pub retention: Arc<Mutex<RetentionBuffer>>,
    pub peer_final_session_seq: Option<u64>,
    pub local_goodbye_sent: bool,
    /// The CHANNEL_ERROR the peer ended the session with, if it sent one.
    pub peer_error: Option<crate::v4::codec::channel::error::ErrorPayload>,
    pub quiescence_deadline: Option<Instant>,
    pub drain_deadline: Option<Instant>,
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    pub audit_links: Arc<SharedAuditLinks>,
    /// The Data lane's commands: CHANNEL_REVOKE forwards there.
    pub data_command_tx: mpsc::Sender<DataCommand>,
    pub config: Arc<SessionConfig>,
}

impl ControlState {
    /// Release the retained packets the peer has reported chained, once per
    /// advance of its progress.
    pub fn release_acknowledged(&mut self) {
        if self.peer_next_seq > self.released_below {
            let released = self.retention.lock().release_below(self.peer_next_seq);
            tracing::trace!(below = self.peer_next_seq, released, "control lane: retention released");
            self.released_below = self.peer_next_seq;
        }
    }
}

/// Audit lane: Audit (0x04) frames.
pub struct AuditState {
    /// Our retained outbound packets (`audit::retention`): AUDIT_GAP
    /// replays from it.
    pub retention: Arc<Mutex<RetentionBuffer>>,
    pub verified_proofs: HashMap<uuid::Uuid, VerifiedProof>,
    pub audit_links: Arc<SharedAuditLinks>,
    /// The audit chains' task: the peer's checkpoints and replays go there.
    pub chains: mpsc::Sender<ChainInput>,
}
