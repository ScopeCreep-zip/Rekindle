//! Crate-level configuration types for IPC transport sessions.
//!
//! These are construction-time parameters, not runtime state.
//! They are Clone + Debug and passed by value to session setup.

use std::sync::Arc;
use std::time::Duration;

use crate::v4::audit::checkpoint::CheckpointConfig;
use crate::v4::audit::memory::AuditMemory;
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::BulkResources;
use crate::v4::session::admission::{AdmissionAudit, PeerAdmission, SameUid};
use crate::v4::session::handshake::HandshakeConfig;
use crate::v4::stream::flow_control::Windows;
use crate::v4::stream::resume::Suspended;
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
    /// How long a lane waits for the write task to take a frame from the
    /// lane's full channel. The write task takes none while the peer
    /// reads nothing, so past this the peer has stopped reading and the
    /// session ends.
    pub send_stall: Duration,
    /// What a transfer sent with no deadline of its caller's is given
    /// (`client::TransferDeadline::ForItsSize`).
    pub transfer: TransferPace,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            rotation_commit: Duration::from_secs(5),
            drain: Duration::from_secs(5),
            reorder_stall: Duration::from_millis(500),
            flush: Duration::from_secs(2),
            send_stall: Duration::from_secs(5),
            transfer: TransferPace::default(),
        }
    }
}

/// How long a transfer is given, as a function of its size: the slowest
/// pace at which a receiver is still taken to be receiving it, and the
/// least any transfer is given whatever its size. One deadline for every
/// size is too short for a large transfer or too long for a small one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferPace {
    /// What the smallest transfer is given: the receiver's application
    /// has this long to take a transfer that costs no time to send.
    pub least: Duration,
    /// The pace below which a transfer is given up on.
    pub bytes_a_second: std::num::NonZeroU64,
}

impl Default for TransferPace {
    /// A minute at least, and a mebibyte a second.
    fn default() -> Self {
        Self { least: Duration::from_secs(60), bytes_a_second: std::num::NonZeroU64::new(1 << 20).expect("a mebibyte is not zero") }
    }
}

impl TransferPace {
    /// The deadline of a transfer of `bytes`: the time they take at the
    /// pace, and never under the least.
    #[must_use]
    pub fn deadline_for(&self, bytes: u64) -> Duration {
        self.least.max(Duration::from_secs(bytes.div_ceil(self.bytes_a_second.get())))
    }
}

/// The workload a session's default queues are sized for
/// (`io::control_loop::lane`, "Capacity model"): this many media streams
/// each way at once.
pub const TARGET_STREAMS: usize = 8;

/// The frame rate of each of [`TARGET_STREAMS`], in frames a second.
pub const TARGET_FRAME_RATE: usize = 120;

/// The Handoff lane's frames a second each way under the target
/// workload: a description of every frame one end streams, and a release
/// of every frame the other does.
pub const TARGET_HANDOFF_FRAMES_A_SECOND: usize = TARGET_STREAMS * TARGET_FRAME_RATE * 2;

/// The Control lane's frames a second each way beside those streams:
/// requests, their answers, acknowledgements, heartbeats.
pub const TARGET_CONTROL_FRAMES_A_SECOND: usize = 200;

/// The Audit lane's frames a second each way beside those streams:
/// checkpoints and their proofs.
pub const TARGET_AUDIT_FRAMES_A_SECOND: usize = 100;

/// The transfers one direction of a session carries at once: one for each
/// value of a stream number.
pub const STREAM_NUMBERS: usize = u8::MAX as usize + 1;

/// The chunks of one transfer a receiver holds out of order
/// (`SessionConfig::reassembler_window`): a sender has no use for more of
/// one transfer's chunks in flight than that.
pub const REASSEMBLER_WINDOW: usize = 256;

/// The depth that takes half a second of `frames_a_second`: how long a
/// lane's taker may stall, under the target workload, before whoever
/// fills its queue is held back. Rounded up to a power of two.
#[must_use]
pub const fn half_a_second_of(frames_a_second: usize) -> usize {
    (frames_a_second / 2).next_power_of_two()
}

/// A depth for each of a session's four lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PerLane {
    pub control: usize,
    pub data: usize,
    pub audit: usize,
    pub handoff: usize,
}

impl PerLane {
    /// `depth` for every lane.
    #[must_use]
    pub const fn all(depth: usize) -> Self {
        Self { control: depth, data: depth, audit: depth, handoff: depth }
    }

    /// The four depths together.
    #[must_use]
    pub const fn total(&self) -> usize {
        self.control + self.data + self.audit + self.handoff
    }

    /// What each lane holds of the target workload in half a second
    /// ([`half_a_second_of`]). The Data lane's small frames are a
    /// transfer's chunks below the bulk threshold and its
    /// acknowledgements, of which one transfer has at most its
    /// reassembly window in flight.
    #[must_use]
    pub const fn of_target_workload() -> Self {
        Self {
            control: half_a_second_of(TARGET_CONTROL_FRAMES_A_SECOND),
            data: REASSEMBLER_WINDOW,
            audit: half_a_second_of(TARGET_AUDIT_FRAMES_A_SECOND),
            handoff: half_a_second_of(TARGET_HANDOFF_FRAMES_A_SECOND),
        }
    }
}

/// How much each of a session's queues holds before whoever fills it
/// waits or is refused. Every queue between two of a session's tasks is
/// bounded by one of these, in items or in bytes. Each field says who
/// fills the queue and what a full one does; a depth trades memory held
/// for how long the filler runs ahead of the taker, and none changes what
/// is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Queues {
    /// Frames the read task has opened for each lane and the lane has not
    /// yet taken. The read task fills them; with one full of frames it
    /// holds for that lane it stops reading until the lane takes one
    /// (`io::wake`), so the peer is held back by the kernel's buffer. An
    /// item is a frame's plaintext, at most its lane's largest body.
    /// Default: [`PerLane::of_target_workload`].
    pub opened: PerLane,
    /// Each lane's sealed packets the write task has not yet taken. A
    /// lane with no room for a packet waits for the write task
    /// (`Deadlines::send_stall`). An item is a packet, at most its lane's
    /// largest. Default: the same as `opened`, since what this end seals
    /// on a lane is what its peer opens on it.
    pub sealed: PerLane,
    /// The session's send window: the bytes of the packets of frames the
    /// application has handed the session and the session has not yet
    /// written. While it is full an application that may wait is held
    /// back, and a router on one of the session's own lanes is refused
    /// (`wire::outbound::OutboundSender`). It is the most memory one
    /// session holds for what its application sends ahead of the peer's
    /// reading, so a process serving many sessions sets it with their
    /// number in mind. Never less than one packet of the largest lane,
    /// whatever is set.
    pub outbound_bytes: u32,
    /// Beside the send window, for the packets of senders that may not
    /// wait (a router answering on one of the session's own lanes): they
    /// take from the window while it has room and nobody waits for it,
    /// and from this otherwise, so an application waiting to send does
    /// not have the lanes' answers refused. Default: an answer at the
    /// Control lane's largest for every frame that lane holds opened.
    pub outbound_reserve_bytes: u32,
    /// Deliveries (requests, notifications, publishes) this end has sent
    /// and the peer has yet to acknowledge or refuse
    /// (`handlers::channel::deliveries`). With as many unanswered the
    /// Control lane sends no further frame of the application's until an
    /// answer arrives, so the frames wait in the send window and the
    /// application is held back by it. An item is a 16-byte message id.
    /// Default: what the peer's Control lane holds opened and this end's
    /// holds sealed together, so a peer no further behind than its own
    /// inbox holds nothing back.
    pub unanswered: usize,
    /// Commands to the Control lane: a transfer's STREAM_OPEN, sent in
    /// order with the lane's own frames, and key rotations. Whoever asks
    /// waits for room; the default, one for each stream number and one
    /// rotation, is every command a session can have waiting, so none
    /// does.
    pub commands: usize,
    /// Commands to the Data lane: an application abandoning an inbound
    /// transfer or forgetting a suspended one. Whoever asks waits for
    /// room. Default: one of each for every stream number.
    pub data_commands: usize,
    /// The peer's transfers open at once, counting each one ended until
    /// the application has taken its end. The peer fills it by opening
    /// transfers; a STREAM_OPEN beyond it is refused
    /// (`StreamIdExhausted`), and the application's taking an end makes
    /// room. It bounds the ends queued for the application; the chunks
    /// queued are bounded by the credit the peer is granted
    /// (`stream::flow_control::Windows`), so the queue itself has no depth
    /// and the Data lane never waits on it. Default: one for each stream
    /// number, so only an application that leaves ends untaken has the
    /// peer refused.
    pub inbound_transfers: usize,
    /// Inbound frames a client's application has yet to take. The lanes
    /// fill it and cannot wait: a request that finds no room is refused
    /// to its sender (`BackpressureExhausted`), and the application's
    /// reading makes room. Default: what the two lanes that fill it,
    /// Control and Handoff, hold opened together, so an application
    /// half a second behind under the target workload refuses nothing.
    pub inbound: usize,
    /// Events one of a client's subscriptions holds for its application
    /// (`client::Subscription`). The Control lane fills it and cannot
    /// wait: an event that finds no room is not kept for that
    /// subscription, which is told how many it missed with the next it
    /// takes. Default: what the Control lane holds opened, so a
    /// subscriber half a second behind under the target workload misses
    /// none.
    pub events: usize,
}

impl Default for Queues {
    fn default() -> Self {
        let lanes = PerLane::of_target_workload();
        Self {
            opened: lanes,
            sealed: lanes,
            // One Data-lane frame at its largest being sealed, and one
            // behind it.
            outbound_bytes: 2 * crate::v4::wire::constants::MAX_BODY_LEN_DATA,
            outbound_reserve_bytes: u32::try_from(lanes.control)
                .unwrap_or(u32::MAX)
                .saturating_mul(crate::v4::wire::outbound::packet_len(crate::v4::wire::constants::MAX_BODY_LEN_CONTROL)),
            unanswered: lanes.control * 2,
            commands: STREAM_NUMBERS + 1,
            data_commands: 2 * STREAM_NUMBERS,
            inbound_transfers: STREAM_NUMBERS,
            inbound: lanes.control + lanes.handoff,
            events: lanes.control,
        }
    }
}

impl Queues {
    /// How many deliveries taken from the peer this end lets go
    /// unacknowledged while more of its frames wait to be handled: half
    /// what its Control lane holds opened. With nothing waiting, whatever
    /// is owed is acknowledged at once. Never less than one.
    #[must_use]
    pub fn acknowledgement_stride(&self) -> u64 {
        u64::try_from(self.opened.control / 2).unwrap_or(u64::MAX).max(1)
    }

    /// The room for audit links on their way to the audit merge: one for
    /// every frame a lane has opened or sealed and not yet chained, which
    /// is at most what the lanes' queues hold. A lane with no room waits.
    #[must_use]
    pub const fn links(&self) -> usize {
        self.opened.total() + self.sealed.total()
    }

    /// The room for sealed chunks on their way to the Data lane: the
    /// lane's depth, and never less than one sender has with `workers`
    /// worker threads at once (`bulk::send::SEALING_PER_WORKER` each).
    #[must_use]
    pub fn sealed_chunks(&self, workers: usize) -> usize {
        self.sealed.data.max(workers * crate::v4::bulk::send::SEALING_PER_WORKER)
    }
}

/// All tunables for a session. Every subsystem reads from this at
/// construction time. Immutable after session setup.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub checkpoint_config: CheckpointConfig,
    pub deadlines: Deadlines,
    pub queues: Queues,
    /// The kernel's send and receive buffer asked for on the session's
    /// socket, in bytes.
    pub socket_buffer_bytes: u32,
    /// The peer's transfers kept suspended for it to continue
    /// (`stream::resume`), when the session negotiates RESUME. The record
    /// is shared by every session made with this configuration or a clone
    /// of it, and outlives each: a server's sessions share its one, and a
    /// dialler that connects again with the configuration it used before
    /// is asked to continue what its last session was sent. Built with
    /// `Suspended::new` to keep for another time or count than the
    /// default.
    pub suspended: Suspended,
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
    /// What the session's audit queues count against, with those of every
    /// other session given the same: the process's one limit by default
    /// (`AuditMemory::process`).
    pub audit_memory: Arc<AuditMemory>,
    /// Inbound Data lane packets with a body of at least this many bytes
    /// are received into a pooled buffer and opened by a bulk worker;
    /// smaller ones are opened by the read task itself.
    pub bulk_decrypt_threshold: u32,
    /// How many chunks of one transfer, from the next to deliver, are
    /// taken out of order. At least one.
    pub reassembler_window: usize,
    /// How many chunks the peer may send ahead of this end's application:
    /// of the session together, and of one transfer
    /// (`stream::flow_control`). A chunk counts until the application
    /// lets go of it, so the session's window is the most receive buffers
    /// this session's application can hold at once: a process serving
    /// many sessions sets it with their number and its receive buffers
    /// (`BulkConfig::recv_buffers`) in mind. Whatever is set is fitted to
    /// what a session can grant ([`Windows::fitted`]). `None`: derived
    /// from the process's receive buffers ([`Windows::of`]).
    pub receive_windows: Option<Windows>,
}

impl SessionConfig {
    /// The windows this session's receiver grants under: the ones set, or
    /// those derived from the process's receive buffers, fitted either way
    /// to what its reassembly takes.
    #[must_use]
    pub fn windows(&self) -> Windows {
        match self.receive_windows {
            Some(chosen) => chosen.fitted(self.reassembler_window),
            None => Windows::of(self.bulk.recv.count(), self.reassembler_window),
        }
    }
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            checkpoint_config: CheckpointConfig::default(),
            deadlines: Deadlines::default(),
            queues: Queues::default(),
            socket_buffer_bytes: 262_144,
            suspended: Suspended::default(),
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
            audit_memory: AuditMemory::process(),
            bulk_decrypt_threshold: 4096,
            reassembler_window: REASSEMBLER_WINDOW,
            receive_windows: None,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transfers_deadline_grows_with_its_size_from_the_least() {
        let pace = TransferPace { least: Duration::from_secs(10), bytes_a_second: std::num::NonZeroU64::new(100).unwrap() };
        assert_eq!(pace.deadline_for(0), Duration::from_secs(10), "nothing to send is given the least");
        assert_eq!(pace.deadline_for(1000), Duration::from_secs(10), "what the least covers at the pace");
        assert_eq!(pace.deadline_for(1001), Duration::from_secs(11), "a byte more is a second more");
        assert_eq!(pace.deadline_for(u64::MAX), Duration::from_secs(u64::MAX.div_ceil(100)));
    }
}
