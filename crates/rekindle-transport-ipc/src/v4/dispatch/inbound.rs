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
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::{self, HandlerError};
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
            &state.imported, router, info, outbound, payload,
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
    let FrameParts { frame, payload, header, session_seq, buffer, replayed: _ } = parts;
    match frame {
        // Channel frames whose state the Data lane owns, sent here by
        // `FrameType::processing_lane`; they carry no stream header.
        FrameType::Channel(ChannelKind::Credit) => {
            handlers::channel::credit::handle(&mut state.stream_credits, &mut state.lane_credit_bytes, payload)
        }
        FrameType::Channel(ChannelKind::Backpressure) => {
            handlers::channel::backpressure::handle_assert(&mut state.backpressure, payload)
        }
        FrameType::Channel(ChannelKind::BackpressureClear) => {
            handlers::channel::backpressure::handle_clear(&mut state.backpressure);
            Ok(())
        }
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
    let DataState {
        inbound, stream_credits, sent_chunks, outbound_in_flight, resume_registry, receiver_cache,
        pending_bulk, retention, audit_links,
        agreed_clearance, active_capabilities, config, ..
    } = state;
    let inbound_link = audit_links.inbound_link.load();
    let mut transfer = Inbound {
        transfers: inbound,
        bulk: pending_bulk,
        outbound,
        inbound_link,
        sack_stride: config.sack_stride_chunks,
    };
    match kind {
        StreamKind::Open => {
            handlers::stream::open::handle(&mut transfer, stream_credits, *agreed_clearance, config, h, payload, session_seq)
        }
        StreamKind::Payload | StreamKind::Fault => handlers::stream::payload::handle(&mut transfer, h, payload, session_seq),
        StreamKind::Fin => handlers::stream::fin::handle(&mut transfer, h, payload, session_seq),
        StreamKind::Resume => {
            handlers::stream::resume::handle(&mut transfer, stream_credits, resume_registry, config, h, payload, session_seq)
        }
        StreamKind::Reset => handlers::stream::reset::handle(&mut transfer, h, payload),
        StreamKind::Cancel => handlers::stream::cancel::handle(
            &mut transfer, resume_registry, *active_capabilities, config, h, payload,
        ),
        StreamKind::Ack => handlers::stream::ack::handle(sent_chunks, &mut retention.lock(), router, info, h, payload),
        StreamKind::Sack => handlers::stream::sack::handle(sent_chunks, &mut retention.lock(), h, payload),
        StreamKind::Nack => handlers::stream::nack::handle(
            outbound_in_flight, sent_chunks, &mut retention.lock(), router, info, h, payload,
        ),
        StreamKind::Credit => handlers::stream::credit::handle(stream_credits, h, payload),
        StreamKind::Reference => handlers::stream::reference::handle(receiver_cache, transfer.outbound, h, payload),
        StreamKind::CancelAck | StreamKind::ResumeDeny => Ok(()),
    }
}

// ── Control lane ────────────────────────────────────────────────

pub fn dispatch_control(
    state: &mut ControlState,
    shared: &SessionStateHandle,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    parts: FrameParts<'_>,
) -> Result<(), HandlerError> {
    let payload = parts.payload;
    match parts.frame {
        FrameType::Channel(kind) => dispatch_channel(state, shared, router, info, outbound, kind, payload),
        // A datagram's handler hands the application a view of the frame's
        // buffer, so it takes the payload as one.
        FrameType::Datagram(kind) => {
            dispatch_datagram(state, router, info, outbound, kind, &parts.buffer.slice_ref(payload))
        }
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
        // The handshake is over before any lane runs.
        ChannelKind::Hello | ChannelKind::HelloAck => Err(HandlerError::FrameDisallowedInState),
        ChannelKind::Goodbye => handlers::channel::goodbye::handle(
            shared, outbound,
            &mut state.peer_final_session_seq,
            &mut state.local_goodbye_sent,
            &mut state.drain_deadline,
            state.send_seq,
            payload,
        ),
        ChannelKind::GoodbyeAck => handlers::channel::goodbye_ack::handle(
            shared,
            state.local_goodbye_sent,
            state.peer_final_session_seq,
            payload,
        ),
        ChannelKind::Ping => handlers::channel::ping::handle(
            outbound,
            &mut state.peer_next_seq,
            state.audit_links.recv_next_seq.load(std::sync::atomic::Ordering::Acquire),
            payload,
        ),
        // The Control lane applies a PONG to its heartbeat state in its
        // frame path (`HeartbeatState::handle_pong`); it never reaches here.
        ChannelKind::Pong => Err(HandlerError::FrameDisallowedInState),
        ChannelKind::Ack => handlers::channel::ack::handle(router, info, payload),
        ChannelKind::Nack => handlers::channel::nack::handle(router, info, payload),
        // The Data lane's, by `FrameType::processing_lane`.
        ChannelKind::Credit | ChannelKind::Backpressure | ChannelKind::BackpressureClear => {
            Err(HandlerError::LaneMismatch { frame: FrameType::Channel(kind), lane: Lane::Control })
        }
        ChannelKind::RotateInit => state.rotation.on_init(outbound, payload),
        ChannelKind::RotateCommit => state.rotation.on_commit(payload),
        ChannelKind::Revoke => handlers::channel::revoke::handle(
            &mut state.subscriptions,
            &state.data_command_tx,
            payload,
        ),
        ChannelKind::ChannelError => handlers::channel::error::handle(shared, &mut state.peer_error, payload),
        ChannelKind::Subscribe => handlers::channel::subscribe::handle(
            &mut state.subscriptions,
            outbound,
            payload,
        ),
        ChannelKind::SubscribeAck
        | ChannelKind::SubscribeDeny
        | ChannelKind::UnsubscribeAck
        | ChannelKind::ConditionsUpdate
        | ChannelKind::CapabilitiesQuery
        | ChannelKind::CapabilitiesReply
        | ChannelKind::QuiesceAck
        | ChannelKind::ResumeAck
        | ChannelKind::SidechannelCredit => Ok(()),
        ChannelKind::Unsubscribe => handlers::channel::unsubscribe::handle(
            &mut state.subscriptions,
            outbound,
            payload,
        ),
        ChannelKind::Quiesce => handlers::channel::quiesce::handle_quiesce(
            shared, outbound,
            &mut state.quiescence_deadline,
            payload,
        ),
        ChannelKind::Resume => handlers::channel::quiesce::handle_resume(
            shared, outbound,
            &mut state.quiescence_deadline,
            payload,
        ),
    }
}

fn dispatch_datagram(
    state: &mut ControlState,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    kind: DatagramKind,
    payload: &bytes::Bytes,
) -> Result<(), HandlerError> {
    match kind {
        DatagramKind::Request => handlers::datagram::request::handle(
            &mut state.pending_requests,
            router, info, outbound,
            payload,
        ),
        DatagramKind::Reply => handlers::datagram::reply::handle(router, info, payload),
        DatagramKind::Notify => handlers::datagram::notify::handle(
            router, info, outbound,
            payload,
        ),
        DatagramKind::Publish => handlers::datagram::publish::handle(
            &state.subscriptions,
            state.agreed_clearance,
            router, info, outbound,
            payload,
        ),
        DatagramKind::Reject => handlers::datagram::reject::handle(router, info, payload),
    }
}

// ── Audit lane ──────────────────────────────────────────────────

pub fn dispatch_audit(
    state: &mut AuditState,
    outbound: &mut Vec<OutboundFrame>,
    parts: FrameParts<'_>,
) -> Result<(), HandlerError> {
    let payload = parts.payload;
    let kind = match parts.frame {
        FrameType::Audit(kind) => kind,
        frame @ (FrameType::Channel(_) | FrameType::Stream(_) | FrameType::Datagram(_) | FrameType::Handoff(_)) => {
            return Err(HandlerError::LaneMismatch { frame, lane: Lane::Audit })
        }
    };
    match kind {
        AuditKind::Checkpoint => handlers::audit::checkpoint::handle(&state.chains, payload),
        AuditKind::Query => handlers::audit::query::handle(
            &state.audit_links, outbound, payload,
        ),
        AuditKind::Proof => handlers::audit::proof::handle(&mut state.verified_proofs, payload),
        AuditKind::Gap => {
            let retention = state.retention.lock();
            handlers::audit::gap::handle(&retention, outbound, payload)
        }
        AuditKind::Replay => handlers::audit::replay::handle(&state.chains, parts.replayed),
    }
}
