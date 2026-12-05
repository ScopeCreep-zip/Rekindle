//! Crate-level configuration types for IPC transport sessions.
//!
//! These are construction-time parameters, not runtime state.
//! They are Clone + Debug and passed by value to session setup.

use std::sync::Arc;
use std::time::Duration;

use crate::v4::audit::checkpoint::CheckpointConfig;
use crate::v4::audit::retention::RetentionConfig;
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::BulkResources;
use crate::v4::dedup::cache::{ReceiverCacheConfig, SenderCacheConfig};
use crate::v4::session::admission::{AdmissionAudit, PeerAdmission, SameUid};
use crate::v4::session::handshake::HandshakeConfig;
use crate::v4::stream::resume::ResumeConfig;
use crate::v4::wire::clearance::Clearance;

/// How long a session waits for what is owed it before it acts on the
/// absence. Each is a bound on one wait; none is a period anything is
/// polled at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadlines {
    /// From this end's ROTATE_INIT to the peer's ROTATE_COMMIT. The
    /// stream is reliable and ordered, so an unanswered INIT is not lost:
    /// the peer is not handling its Control lane, and the session ends.
    pub rotation_commit: Duration,
    /// From this end's GOODBYE to the session's end: what the peer has to
    /// answer with its own, and the lanes to drain.
    pub drain: Duration,
    /// How long a sequence may be absent from an audit chain, with later
    /// ones present and nothing in a sealing or opening pipeline, before
    /// it is taken as missing: the peer is asked to replay it (inbound),
    /// or the session ends (outbound). Reordering by the workers resolves
    /// in milliseconds.
    pub reorder_stall: Duration,
    /// How long a closing connection's lanes have to flush what they hold
    /// to a peer that has stopped reading, before the socket is shut
    /// under them.
    pub flush: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            rotation_commit: Duration::from_secs(5),
            drain: Duration::from_secs(5),
            reorder_stall: Duration::from_millis(500),
            flush: Duration::from_secs(2),
        }
    }
}

/// How many items each of a session's queues holds before whoever fills
/// it waits or is refused. Every queue between two of a session's tasks
/// is one of these: none is unbounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Queues {
    /// Each lane's sealed frames for the write task, each lane's opened
    /// frames from the read task's side of the audit merge, the links for
    /// the audit merge, and the sealed chunks for the Data lane. The last
    /// holds every chunk a sender has with the workers at once
    /// (`bulk::send::SEALING_PER_WORKER` per worker thread), which
    /// [`Self::sealed_chunks`] ensures.
    pub lane: usize,
    /// Frames the application has handed the session to send and the
    /// Control lane has not yet sealed. While it is full an application
    /// that may wait is held back, and a router on one of the session's
    /// own lanes is refused (`wire::outbound::OutboundSender`).
    pub outbound: usize,
    /// Commands to the Control lane: sequenced sends and key rotations.
    pub commands: usize,
    /// Transfers whose chunks are all dispatched and whose STREAM_FIN the
    /// Data lane has yet to send.
    pub pending_fins: usize,
    /// Commands to the Data lane.
    pub data_commands: usize,
    /// Received chunks and transfer ends on their way to the application.
    pub delivery: usize,
    /// Inbound frames a client's application has yet to take.
    pub inbound: usize,
    /// The write task's failures for the Control lane: the first ends the
    /// session.
    pub write_errors: usize,
}

impl Default for Queues {
    fn default() -> Self {
        Self {
            lane: 256,
            outbound: 1024,
            commands: 64,
            pending_fins: 64,
            data_commands: 64,
            delivery: 64,
            inbound: 256,
            write_errors: 4,
        }
    }
}

impl Queues {
    /// The room for sealed chunks on their way to the Data lane: the
    /// lane's depth, and never less than one sender has with `workers`
    /// worker threads at once.
    #[must_use]
    pub fn sealed_chunks(&self, workers: usize) -> usize {
        self.lane.max(workers * crate::v4::bulk::send::SEALING_PER_WORKER)
    }
}

/// All tunables for a session. Every subsystem reads from this at
/// construction time. Immutable after session setup.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub checkpoint_config: CheckpointConfig,
    pub retention_config: RetentionConfig,
    pub deadlines: Deadlines,
    pub queues: Queues,
    /// The kernel's send and receive buffer asked for on the session's
    /// socket, in bytes.
    pub socket_buffer_bytes: u32,
    pub initial_stream_credit_chunks: u32,
    pub initial_lane_credit_bytes: u32,
    pub resume_config: ResumeConfig,
    pub sender_cache_config: SenderCacheConfig,
    pub receiver_cache_config: ReceiverCacheConfig,
    /// Bytes per arena slot. Page-aligned upward. Default: 16 MiB.
    /// Must fit in u32 for the ArenaSetup wire format.
    pub arena_slot_size: usize,
    /// Number of arena slots. Default: 8.
    /// Must fit in u16 for the ArenaSetup wire format.
    pub arena_slot_count: usize,
    /// Whether to compute BLAKE3 on publish / verify on read.
    pub arena_integrity_check: bool,
    pub heartbeat_interval_ms: u64,
    pub heartbeat_miss_limit: u32,
    pub heartbeat_response_timeout_ms: u64,
    pub max_pending_requests: usize,
    pub max_subscriptions: usize,
    pub max_pending_bytes_per_session: u64,
    /// Most connections a server holds at once, handshakes in progress
    /// included; a dialler beyond them waits in the listen backlog.
    pub max_connections: u32,
    /// Most connections one user (by the kernel's peer uid) may hold at once,
    /// handshakes in progress included; checked when a connection is
    /// accepted, before any handshake work. `None`: no per-user limit.
    pub max_connections_per_uid: Option<u32>,
    /// The workers and buffers bulk transfers run on. The process's one
    /// set by default (`BulkResources::process`); a process that sizes
    /// them itself builds one `BulkResources` at startup and gives it to
    /// every session.
    pub bulk: Arc<BulkResources>,
    /// What the session counts into: the process's one set by default
    /// (`BulkCounters::process`).
    pub counters: Arc<BulkCounters>,
    /// Inbound Data lane packets with a body of at least this many bytes
    /// are received into a pooled buffer and opened by a bulk worker;
    /// smaller ones are opened by the read task itself.
    pub bulk_decrypt_threshold: u32,
    /// Reassembler window size. Must be power of two.
    pub reassembler_window: usize,
    /// Delivered inbound chunks between STREAM_SACKs: the sender releases
    /// the acknowledged chunks' packets from its retention.
    pub sack_stride_chunks: u32,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            checkpoint_config: CheckpointConfig::default(),
            retention_config: RetentionConfig::default(),
            deadlines: Deadlines::default(),
            queues: Queues::default(),
            socket_buffer_bytes: 262_144,
            initial_stream_credit_chunks: 64,
            initial_lane_credit_bytes: 1_048_576,
            resume_config: ResumeConfig::default(),
            sender_cache_config: SenderCacheConfig::default(),
            receiver_cache_config: ReceiverCacheConfig::default(),
            arena_slot_size: 16 * 1024 * 1024,
            arena_slot_count: 8,
            arena_integrity_check: true,
            heartbeat_interval_ms: 15_000,
            heartbeat_miss_limit: 3,
            heartbeat_response_timeout_ms: 5_000,
            max_pending_requests: 4096,
            max_subscriptions: 256,
            max_pending_bytes_per_session: 1_073_741_824,
            max_connections: 256,
            max_connections_per_uid: None,
            bulk: BulkResources::process(),
            counters: BulkCounters::process(),
            bulk_decrypt_threshold: 4096,
            reassembler_window: 256,
            sack_stride_chunks: 4,
        }
    }
}

/// Server construction config.
pub struct ServerConfig {
    pub session: SessionConfig,
    pub handshake: HandshakeConfig,
    /// Decides on every dialler after Noise msg1, before the server answers
    /// (`session::admission`). Default: any key of the server's own user,
    /// the clearance left to `handshake` and the dialler's proposal.
    pub admission: Arc<dyn PeerAdmission>,
    /// Receives every admission decision (`session::admission::
    /// AdmissionEvent`). `None`: decisions go to `tracing` only.
    pub audit: Option<Arc<dyn AdmissionAudit>>,
    /// How long after an accept failed for want of a descriptor or
    /// memory the next is tried, when no connection of the server ends
    /// sooner (which frees one, and is acted on at once).
    pub accept_retry: Duration,
}

/// The default admission: any key of the server's own user.
fn same_uid() -> Arc<dyn PeerAdmission> {
    Arc::new(SameUid { clearance: Clearance::TopSecret })
}

impl ServerConfig {
    pub fn new() -> Self {
        Self {
            session: SessionConfig::default(),
            handshake: HandshakeConfig::default(),
            admission: same_uid(),
            audit: None,
            accept_retry: Duration::from_secs(1),
        }
    }

    /// This config deciding on diallers under `admission`.
    #[must_use]
    pub fn with_admission(mut self, admission: Arc<dyn PeerAdmission>) -> Self {
        self.admission = admission;
        self
    }

    /// This config recording every admission decision to `audit`.
    #[must_use]
    pub fn with_audit(mut self, audit: Arc<dyn AdmissionAudit>) -> Self {
        self.audit = Some(audit);
        self
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self::new()
    }
}
