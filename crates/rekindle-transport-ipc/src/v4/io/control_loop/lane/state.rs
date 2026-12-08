//! Per-lane state structs — the interface contract.
//!
//! Each struct groups exactly the fields its lane's handlers mutate.
//! dispatch/inbound.rs destructures these and passes references to
//! each handler. A handler cannot access state outside its parameter
//! list — the compiler enforces isolation.
//!
//! Each has one constructor, which a connection and a test both build it
//! with: a session's lane state is what its constructor makes of the
//! session's configuration and handles, nowhere restated.
//!
//! Shared concerns live in their owning tasks:
//! - `session_state` → `SharedSessionState` (RwLock, Control lane writes)
//! - the chains, their positions and what is kept of them → audit_merge
//!   (`SharedAuditLinks` publishes the positions)

use std::sync::Arc;

use crate::v4::clock::Instant;

use tokio::sync::mpsc;

use crate::v4::config::SessionConfig;
use crate::v4::handlers::channel::deliveries::{Received, Unacknowledged};
use crate::v4::handlers::channel::pending_requests::PendingRequestTracker;
use crate::v4::handlers::channel::rotate::KeyRotation;
use crate::v4::handlers::channel::subscribe::PeerInterest;
use crate::v4::handlers::stream::transfer::{Bodies, Inbound, Keeping};
use crate::v4::io::control_loop::audit_merge::ChainInput;
use crate::v4::io::control_loop::shared_state::SharedAuditLinks;
use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::stream::inbound::InboundTransfers;
use crate::v4::stream::resume::Session;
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
    /// Where a slot's content is copied to be proved against its digest
    /// (`SharedArena::read`), kept from one slot to the next: its
    /// allocation is made once, at the largest slot proved.
    #[cfg(target_os = "linux")]
    pub proved: Vec<u8>,
    #[cfg(target_os = "linux")]
    pub sidechannel: Option<Arc<SideChannel>>,
    #[cfg(target_os = "linux")]
    pub pending_arena_fds: Option<(std::os::unix::io::OwnedFd, std::os::unix::io::OwnedFd)>,
    pub conn_id: u64,
}

/// Data lane: Stream (0x02) frames + the rerouted CHANNEL_CREDIT.
pub struct DataState {
    /// Every open inbound transfer (`stream::inbound`): the one record of
    /// which streams carry one, and of the credit granted to the peer.
    pub inbound: InboundTransfers,
    /// Our transfers being dispatched, the one record of which streams
    /// carry one outbound: the peer's answer to one (STREAM_ACK,
    /// STREAM_NACK) ends it, the peer's credit frames raise their limits,
    /// and every one stops when this state is dropped.
    pub outbound_in_flight: crate::v4::bulk::send::Granter,
    /// The application's bulk channel: inbound chunks and transfer ends,
    /// in the order they happened. Sending never waits.
    pub deliveries: mpsc::UnboundedSender<BulkDataSignal>,
    pub pending_outbound: Vec<OutboundFrame>,
    /// The audit chains' positions: STREAM_ACK states the inbound one.
    pub audit_links: Arc<SharedAuditLinks>,
    /// The audit chains' task: what the peer states of a chain in a
    /// STREAM_ACK goes there to be compared.
    pub chains: mpsc::Sender<ChainInput>,
    /// The session, as its interrupted transfers are kept under
    /// (`stream::resume`): its peer, its id, the clearance it agreed.
    pub session: Session,
    pub active_capabilities: CapabilityBits,
    /// The session's configuration; the record of suspended transfers it
    /// shares with the others made from it is `config.suspended`.
    pub config: Arc<SessionConfig>,
    /// The session's held message bodies: filled here, by the transfers
    /// on body streams, and taken by the Control lane's datagrams.
    pub bodies: Bodies,
}

impl DataState {
    /// The Data lane's state at the start of `session`: no transfer open
    /// either way, granting under the receive windows of `config`,
    /// holding message bodies in `bodies`.
    #[must_use]
    pub fn new(
        outbound_in_flight: crate::v4::bulk::send::Granter,
        deliveries: mpsc::UnboundedSender<BulkDataSignal>,
        audit_links: Arc<SharedAuditLinks>,
        chains: mpsc::Sender<ChainInput>,
        session: Session,
        active_capabilities: CapabilityBits,
        config: Arc<SessionConfig>,
        bodies: Bodies,
    ) -> Self {
        Self {
            bodies,
            inbound: InboundTransfers::new(config.reassembler_window, config.windows(), config.queues.inbound_transfers),
            outbound_in_flight,
            deliveries,
            pending_outbound: Vec::new(),
            audit_links,
            chains,
            session,
            active_capabilities,
            config,
        }
    }

    /// The inbound transfer steps for what the lane does outside a frame's
    /// dispatch (a bulk chunk, an abandonment, a suspended transfer's
    /// time, the session's end): their answers are queued on
    /// `pending_outbound`.
    pub fn transfers(&mut self) -> Inbound<'_> {
        let Self { inbound, deliveries, pending_outbound, audit_links, session, active_capabilities, config, bodies, .. } = self;
        Inbound {
            bodies,
            transfers: inbound,
            bulk: deliveries,
            outbound: pending_outbound,
            chain: audit_links.inbound.load(),
            keeping: Keeping {
                suspended: &config.suspended,
                session: *session,
                negotiated: active_capabilities.contains(CapabilityBits::RESUME),
            },
        }
    }
}

/// Control lane: Channel (0x01) + Datagram (0x03) frames.
pub struct ControlState {
    pub rotation: KeyRotation,
    /// Our deliveries the peer has yet to answer
    /// (`handlers::channel::deliveries`): its CHANNEL_ACK and CHANNEL_NACK
    /// settle them, and while it is full the lane sends no further frame
    /// of the application's.
    pub unacknowledged: Unacknowledged,
    /// The peer's deliveries, counted, and the acknowledgement owed for
    /// those the application took.
    pub received: Received,
    /// The peer's requests the application took and has yet to answer:
    /// what this end owes an answer, and until when.
    pub pending_requests: PendingRequestTracker,
    /// How the answer to a request is sent when the application gives it
    /// (`router::Answer`): on the session's own outbound queue, so the
    /// lane sends it in order with everything else the application sends,
    /// and only if it is owed; its body first, when it is beyond a frame.
    pub answers: crate::v4::router::Answers,
    /// The session's held message bodies: what a datagram naming its
    /// body takes its payload from (`handlers::stream::transfer`).
    pub bodies: Bodies,
    /// The peer's subscriptions to this end's events: registered here,
    /// read by whoever publishes to the peer (`topics::Publisher`).
    pub subscriptions: PeerInterest,
    pub last_ping_nonce: Option<u64>,
    pub previous_ping_nonce: Option<u64>,
    pub last_pong_received: Option<Instant>,
    pub heartbeat_miss_count: u32,
    /// The peer's last report (PING, PONG) of its progress: it has chained
    /// every sequence of ours below this.
    pub peer_next_seq: u64,
    /// The progress last passed on to the chains.
    pub released_below: u64,
    /// The peer's GOODBYE was taken.
    pub peer_said_goodbye: bool,
    /// This end's GOODBYE was sent, by its application or in answer to
    /// the peer's.
    pub local_goodbye_sent: bool,
    /// The peer acknowledged this end's GOODBYE. With the peer's own
    /// GOODBYE taken, the close is complete, whichever of the two came
    /// first (`handlers::channel::goodbye_ack::complete`).
    pub local_goodbye_acked: bool,
    /// The CHANNEL_ERROR the peer ended the session with, if it sent one.
    pub peer_error: Option<crate::v4::handlers::channel::error::PeerError>,
    pub drain_deadline: Option<Instant>,
    pub agreed_clearance: Clearance,
    pub audit_links: Arc<SharedAuditLinks>,
    /// The audit chains' task: the peer's progress goes there
    /// (`ChainInput::PeerChained`).
    pub chains: mpsc::Sender<ChainInput>,
    pub config: Arc<SessionConfig>,
}

impl ControlState {
    /// The Control lane's state at a session's start: nothing sent,
    /// nothing received, the peer's subscriptions kept in `subscriptions`,
    /// the answers to its requests sent through `answers`, the bodies of
    /// its larger messages taken from `bodies`, under the bounds of
    /// `config`.
    #[must_use]
    pub fn new(
        rotation: KeyRotation,
        subscriptions: PeerInterest,
        answers: crate::v4::router::Answers,
        bodies: Bodies,
        audit_links: Arc<SharedAuditLinks>,
        chains: mpsc::Sender<ChainInput>,
        agreed_clearance: Clearance,
        config: Arc<SessionConfig>,
    ) -> Self {
        Self {
            bodies,
            rotation,
            // A request sent is either not yet acknowledged or refused
            // (at most the window of them) or taken and awaiting its
            // answer (at most as many as the peer takes unanswered, which
            // is this end's own bound when both run one configuration):
            // a peer that keeps to that never has one forgotten.
            unacknowledged: Unacknowledged::new(
                config.queues.unanswered,
                config.queues.unanswered.saturating_add(config.max_pending_requests),
            ),
            received: Received::default(),
            pending_requests: PendingRequestTracker::new(config.max_pending_requests),
            answers,
            subscriptions,
            last_ping_nonce: None,
            previous_ping_nonce: None,
            last_pong_received: None,
            heartbeat_miss_count: 0,
            peer_next_seq: 0,
            released_below: 0,
            peer_said_goodbye: false,
            local_goodbye_sent: false,
            local_goodbye_acked: false,
            peer_error: None,
            drain_deadline: None,
            agreed_clearance,
            audit_links,
            chains,
            config,
        }
    }

    /// Tell the chains of the peer's progress, once per advance of it: the
    /// link inputs of what it has chained are kept for it no longer
    /// (`audit::replay`). A report the chains' queue has no room for is
    /// made again with the peer's next.
    pub fn release_acknowledged(&mut self) {
        if self.peer_next_seq > self.released_below
            && self.chains.try_send(ChainInput::PeerChained { below: self.peer_next_seq }).is_ok()
        {
            tracing::trace!(below = self.peer_next_seq, "control lane: the peer's progress passed to the chains");
            self.released_below = self.peer_next_seq;
        }
    }
}

/// Audit lane: Audit (0x04) frames.
pub struct AuditState {
    /// The audit chains' task: the peer's checkpoints, queries, gaps and
    /// replays go there.
    pub chains: mpsc::Sender<ChainInput>,
}
