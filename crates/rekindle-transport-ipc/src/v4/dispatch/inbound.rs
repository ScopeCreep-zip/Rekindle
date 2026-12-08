//! Per-lane dispatch functions — the single wiring point between lane
//! tasks and handlers.
//!
//! Four functions, one per lane. Each takes its lane's state struct by
//! `&mut`, destructures it, and passes exact subsystem references to
//! each handler. A handler cannot access state outside its parameter
//! list — the compiler enforces isolation.
//!
//! Each function takes the frame's `FrameParts`, whose `frame` is its
//! type (`wire::frame_kind::FrameType`), parsed once by `FrameLoop`, and
//! matches on it. A type its lane does not carry is `LaneMismatch`. The
//! kind matches have no wildcard: a new kind, declared in
//! `wire::frame_kind`, does not compile until its arm is here.

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::handlers::stream::transfer::{Inbound, Keeping};
use crate::v4::handlers::{self, HandlerError};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::io::control_loop::lane::state::{
    AuditState, ControlState, DataState, HandoffState,
};
use crate::v4::io::control_loop::lane::FrameParts;
use crate::v4::io::control_loop::shared_state::SessionStateHandle;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::frame_kind::{AuditKind, ChannelKind, DatagramKind, FrameType, HandoffKind, StreamKind};
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::OutboundFrame;

// ── Handoff lane ────────────────────────────────────────────────

pub fn dispatch_handoff(
    state: &mut HandoffState,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    parts: FrameParts<'_>,
) -> Result<(), HandlerError> {
    let payload = parts.payload;
    let kind = match parts.frame {
        FrameType::Handoff(kind) => kind,
        frame @ (FrameType::Channel(_) | FrameType::Stream(_) | FrameType::Datagram(_) | FrameType::Audit(_)) => {
            return Err(HandlerError::LaneMismatch { frame, lane: Lane::Handoff })
        }
    };
    match kind {
        #[cfg(target_os = "linux")]
        HandoffKind::ArenaWrite => handlers::streaming::arena_write::handle(
            &state.imported, &mut state.proved, router, info, outbound, payload,
        ),
        #[cfg(target_os = "linux")]
        HandoffKind::SlotRelease => handlers::streaming::slot_release::handle(&state.offered, payload),
        #[cfg(target_os = "linux")]
        HandoffKind::ArenaSetup => handlers::streaming::arena_setup::handle(
            &mut state.imported, &mut state.pending_arena_fds, state.sidechannel.as_deref(),
            outbound, payload,
        ),
        #[cfg(target_os = "linux")]
        HandoffKind::ArenaAck => handlers::streaming::arena_ack::handle(&state.offered, state.conn_id, payload),
        #[cfg(target_os = "linux")]
        HandoffKind::DmaBufRef => handlers::streaming::dmabuf_ref::handle(
            state.sidechannel.as_deref(), router, info, payload,
        ),
        // Shared-memory streaming is Linux-only; it is never negotiated
        // elsewhere.
        #[cfg(not(target_os = "linux"))]
        HandoffKind::ArenaWrite | HandoffKind::SlotRelease
        | HandoffKind::ArenaSetup | HandoffKind::ArenaAck | HandoffKind::DmaBufRef => {
            let (_, _, _, _) = (state, router, info, outbound);
            Err(HandlerError::FrameDisallowedInState)
        }
    }
}

// ── Data lane ───────────────────────────────────────────────────

pub fn dispatch_data(
    state: &mut DataState,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    parts: FrameParts<'_>,
) -> Result<(), HandlerError> {
    let FrameParts { frame, payload, header, session_seq, buffer } = parts;
    match frame {
        // The Channel frame whose state the Data lane owns, sent here by
        // `FrameType::processing_lane`; it carries no stream header.
        FrameType::Channel(ChannelKind::Credit) => handlers::channel::credit::handle(&state.outbound_in_flight, payload),
        FrameType::Stream(kind) => {
            let h = header.ok_or(HandlerError::MissingStreamHeader)?;
            dispatch_stream(state, router, info, outbound, h, kind, buffer, session_seq)
        }
        // Every other Channel kind is the Control lane's
        // (`dispatch_channel`, exhaustive over them).
        FrameType::Channel(_) | FrameType::Datagram(_) | FrameType::Audit(_) | FrameType::Handoff(_) => {
            Err(HandlerError::LaneMismatch { frame, lane: Lane::Data })
        }
    }
}

fn dispatch_stream(
    state: &mut DataState,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    h: &StreamHeaderInfo,
    kind: StreamKind,
    // A stream frame's payload is its whole decrypted buffer: its class and
    // kind are in the header.
    payload: &bytes::Bytes,
    session_seq: u64,
) -> Result<(), HandlerError> {
    let DataState { inbound, outbound_in_flight, deliveries, audit_links, chains, session, active_capabilities, config, bodies, .. } = state;
    let keeping = Keeping {
        suspended: &config.suspended,
        session: *session,
        negotiated: active_capabilities.contains(CapabilityBits::RESUME),
    };
    let mut transfer = Inbound { transfers: inbound, bulk: deliveries, outbound, chain: audit_links.inbound.load(), keeping, bodies };
    match kind {
        // The peer's transfers to this end.
        StreamKind::Open => handlers::stream::open::handle(&mut transfer, session.clearance, h, payload, session_seq),
        StreamKind::Payload => handlers::stream::payload::handle(&mut transfer, h, payload, session_seq),
        StreamKind::Resume => handlers::stream::resume::handle(&mut transfer, router, info, h, payload, session_seq),
        StreamKind::Reset => handlers::stream::reset::handle(&mut transfer, h, payload),
        StreamKind::Cancel => handlers::stream::cancel::handle(&mut transfer, h, payload),
        StreamKind::Reference => handlers::stream::reference::handle(&mut transfer, router, info, h, payload),
        // The peer's answers to this end's own.
        StreamKind::Ack => handlers::stream::ack::handle(outbound_in_flight, chains, router, info, h, payload),
        StreamKind::Nack => handlers::stream::nack::handle(outbound_in_flight, router, info, h, payload),
        StreamKind::Credit => handlers::stream::credit::handle(outbound_in_flight, h, payload),
        StreamKind::Held => handlers::stream::held::handle(outbound_in_flight, router, info, h, payload),
        StreamKind::ResumeDeny => handlers::stream::resume::denied(outbound_in_flight, h, payload),
    }
}

// ── Control lane ────────────────────────────────────────────────

/// `delivery` is the frame's number when it is a delivery
/// (`handlers::channel::deliveries`), counted by the lane as it arrived.
pub fn dispatch_control(
    state: &mut ControlState,
    shared: &SessionStateHandle,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    delivery: Option<std::num::NonZeroU64>,
    parts: FrameParts<'_>,
) -> Result<(), HandlerError> {
    let payload = parts.payload;
    match parts.frame {
        FrameType::Channel(kind) => dispatch_channel(state, shared, router, info, outbound, kind, payload),
        // A datagram's handler hands the application a view of the frame's
        // buffer, so it takes the payload as one.
        FrameType::Datagram(kind) => dispatch_datagram(state, router, info, kind, delivery, &parts.buffer.slice_ref(payload)),
        frame @ (FrameType::Stream(_) | FrameType::Audit(_) | FrameType::Handoff(_)) => {
            Err(HandlerError::LaneMismatch { frame, lane: Lane::Control })
        }
    }
}

fn dispatch_channel(
    state: &mut ControlState,
    shared: &SessionStateHandle,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    kind: ChannelKind,
    payload: &[u8],
) -> Result<(), HandlerError> {
    match kind {
        // The handshake is over before any lane runs, and the Control lane
        // applies a PONG to its heartbeat state in its own frame path
        // (`HeartbeatState::handle_pong`): none of the three reaches here.
        ChannelKind::Hello | ChannelKind::HelloAck | ChannelKind::Pong => Err(HandlerError::FrameDisallowedInState),
        // Each half of a close is recorded by its handler, and either may
        // be the one that completes it (`goodbye_ack::complete`).
        ChannelKind::Goodbye => {
            handlers::channel::goodbye::handle(
                shared, outbound,
                &mut state.peer_said_goodbye,
                &mut state.local_goodbye_sent,
                &mut state.drain_deadline,
                state.config.deadlines.drain,
                payload,
            )?;
            handlers::channel::goodbye_ack::complete(shared, state.local_goodbye_acked, state.peer_said_goodbye)
        }
        ChannelKind::GoodbyeAck => handlers::channel::goodbye_ack::handle(
            shared,
            state.local_goodbye_sent,
            &mut state.local_goodbye_acked,
            state.peer_said_goodbye,
            payload,
        ),
        ChannelKind::Ping => handlers::channel::ping::handle(
            outbound,
            &mut state.peer_next_seq,
            state.audit_links.recv_next_seq.load(std::sync::atomic::Ordering::Acquire),
            payload,
        ),
        ChannelKind::Ack => handlers::channel::ack::handle(&mut state.unacknowledged, router, info, payload),
        ChannelKind::Nack => handlers::channel::nack::handle(&mut state.unacknowledged, router, info, payload),
        // The Data lane's, by `FrameType::processing_lane`.
        ChannelKind::Credit => Err(HandlerError::LaneMismatch { frame: FrameType::Channel(kind), lane: Lane::Control }),
        ChannelKind::RotateInit => state.rotation.on_init(outbound, payload),
        ChannelKind::RotateCommit => state.rotation.on_commit(payload),
        ChannelKind::Revoke => handlers::channel::revoke::handle(router, info, payload),
        ChannelKind::ChannelError => handlers::channel::error::handle(shared, &mut state.peer_error, payload),
        // The peer's subscriptions to this end's events, and its answers
        // to this end's own.
        ChannelKind::Subscribe => handlers::channel::subscribe::handle(&mut state.subscriptions.registry(), outbound, payload),
        ChannelKind::SubscribeAck => handlers::channel::subscribe::acknowledged(router, info, payload),
        ChannelKind::SubscribeDeny => handlers::channel::subscribe::refused(router, info, payload),
        ChannelKind::Unsubscribe => handlers::channel::unsubscribe::handle(&mut state.subscriptions.registry(), outbound, payload),
        ChannelKind::UnsubscribeAck => handlers::channel::unsubscribe::acknowledged(router, info, payload),
    }
}

/// A datagram's handler queues no answer: a delivery (REQUEST, NOTIFY,
/// PUBLISH) is answered by the Control lane from what its handler
/// returns (`handlers::channel::deliveries`), and the others need none.
/// The peer's answers to this end's requests (REPLY, REJECT) are held to
/// the record of what this end sent, as its acknowledgements and refusals
/// are, before the application is told.
fn dispatch_datagram(
    state: &mut ControlState,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    kind: DatagramKind,
    delivery: Option<std::num::NonZeroU64>,
    payload: &bytes::Bytes,
) -> Result<(), HandlerError> {
    match kind {
        DatagramKind::Request => {
            // A request is a delivery, and the lane numbers every one: a
            // request with no number did not come through the lane.
            let delivery = delivery.ok_or(HandlerError::FrameDisallowedInState)?;
            handlers::datagram::request::handle(&mut state.pending_requests, &state.answers, &state.bodies, router, info, delivery, payload)
        }
        DatagramKind::Reply => handlers::datagram::reply::handle(&mut state.unacknowledged, &state.bodies, router, info, payload),
        DatagramKind::Notify => handlers::datagram::notify::handle(&state.bodies, router, info, payload),
        DatagramKind::Publish => handlers::datagram::publish::handle(state.agreed_clearance, router, info, payload),
        DatagramKind::Reject => handlers::datagram::reject::handle(&mut state.unacknowledged, router, info, payload),
    }
}

// ── Audit lane ──────────────────────────────────────────────────

/// Every Audit frame's effect is the chains' owner's to apply
/// (`io::control_loop::audit_merge`), which also sends what answers it:
/// the Audit lane queues none.
pub fn dispatch_audit(state: &mut AuditState, parts: FrameParts<'_>) -> Result<(), HandlerError> {
    let payload = parts.payload;
    let kind = match parts.frame {
        FrameType::Audit(kind) => kind,
        frame @ (FrameType::Channel(_) | FrameType::Stream(_) | FrameType::Datagram(_) | FrameType::Handoff(_)) => {
            return Err(HandlerError::LaneMismatch { frame, lane: Lane::Audit })
        }
    };
    match kind {
        AuditKind::Checkpoint => handlers::audit::checkpoint::handle(&state.chains, payload),
        AuditKind::Query => handlers::audit::query::handle(&state.chains, payload),
        AuditKind::Gap => handlers::audit::gap::handle(&state.chains, payload),
        AuditKind::Replay => handlers::audit::replay::handle(&state.chains, payload),
    }
}
