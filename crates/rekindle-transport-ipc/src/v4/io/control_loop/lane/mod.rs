//! Per-lane task module — four concrete run functions, one FrameLoop commodity.
//!
//! # Architecture
//!
//! ```text
//! read task (io_uring, std::thread)
//!   ├─► control::run  — Channel (0x01) + Datagram (0x03), heartbeat, lifecycle
//!   ├─► data::run     — Stream (0x02), bulk decrypt, FIN tracking
//!   ├─► audit::run    — Audit (0x04)
//!   └─► handoff::run  — Handoff/Streaming (0x05)
//!         │
//!         └─► audit_merge::run — collects LinkInputs, maintains chains
//! ```
//!
//! Each lane task owns its subsystem state exclusively. No sharing, no
//! locking on the per-frame hot path. Cross-lane state (session_state,
//! shutting_down, capabilities) is in `SharedSessionState` behind a
//! `parking_lot::RwLock`. Audit chain current links are in
//! `SharedAuditLinks` behind `AtomicU64` arrays (RCU pattern).
//!
//! # Commodity infrastructure
//!
//! `FrameLoop` owns only what ALL lanes need unconditionally: audit_tx,
//! lane_channels, encoder, and the reusable outbound buffer. Router and ConnectionInfo are NOT in FrameLoop — the Audit
//! lane doesn't use them.
//!
//! `handle_frame` is every lane's per-frame path. Its dispatch step is
//! synchronous: a frame's effects are applied before the first `.await`,
//! so dropping the future inside `tokio::select!` never half-applies one.
//!
//! # Capacity model
//!
//! Target workload: 8 concurrent 4K NV12 120fps streams.
//!
//! Per-stream frame rate:
//! - 120 SharedMemRef (ArenaWrite) + 120 SlotRelease = 240 Handoff frames/sec
//! - Per 8 streams: 1920 Handoff frames/sec
//!
//! Per-stream data rate:
//! - 12,441,600 bytes/frame × 120fps = 1.49 GiB/s per stream
//! - Per 8 streams: 11.9 GiB/s total payload (shared memory, not socket)
//!
//! Control overhead at 8 streams:
//! - (65 + 57) × 120 × 8 = 117 KB/s wire bytes for SharedMemRef + SlotRelease
//! - 0.008% of data bandwidth
//!
//! Lane isolation guarantee:
//! - Key rotation (5ms AEAD rekey) on Control lane does NOT block
//!   Handoff lane's 1920 frames/sec. Zero frame drops during rotation.
//! - Bulk reassembly on Data lane does NOT block Handoff lane.
//! - Audit chain advancement on audit_merge does NOT block any lane —
//!   LinkInputs flow via async .send().await, chain links are read via
//!   AtomicU64 (SharedAuditLinks).
//!
//! IO bottleneck: `u->iolock` in `unix_stream_read_generic` serializes
//! all reads on one socket. The io_uring read task (single OS thread)
//! is the throughput ceiling. Lane sharding eliminates the PROCESSING
//! bottleneck (per-frame handler dispatch), not the IO bottleneck.
//! Estimated read task throughput: ~50K small frames/sec (256-byte
//! datagrams, i7-10875H, kernel 6.18, sk_sndbuf=256KiB).
//! At 1920 Handoff + ~200 Control + ~100 Audit = ~2220 inline frames/sec,
//! the read task uses ~4.4% of capacity.
//!
//! # Acceptance criteria
//!
//! 1. Zero frame drops during key rotation at 8×4K120 concurrent streams.
//!    Validated by: rotation handler on Control lane while Handoff lane
//!    processes ArenaWrite/SlotRelease without interruption.
//!
//! 2. Audit chain integrity under concurrent lane processing.
//!    Validated by: all 4 lanes send LinkInputs to audit_merge via
//!    .send().await (NEVER try_send). Merge task reorders by session_seq.
//!    Chain entries emitted in global order. Compare sharded chain output
//!    to sequential chain output — must be identical.
//!
//! 3. Session state transitions are atomic and visible to all lanes.
//!    Validated by: Control lane sets shutting_down=true in
//!    SharedSessionState. Data lane's next frame gate check rejects
//!    STREAM_OPEN. Handoff lane's next frame gate check rejects
//!    ArenaSetup. No stale state window.
//!
//! 4. Graceful shutdown drains all in-flight frames.
//!    Validated by: read task drops LaneInboundChannels → all lane
//!    receivers return None → lane tasks break → drop audit_merge_tx
//!    clones → merge task breaks → write task drains remaining
//!    outbound → socket closes.
//!
//! 5. Arena slot lifecycle correctness under concurrent streams.
//!    Validated by: SharedArena CAS state machine (FREE→ACQUIRED→
//!    IN_FLIGHT→FREE) is independent of lane task scheduling.
//!    SlotRelease processed by Handoff lane, return_slot CAS succeeds
//!    regardless of what Control/Data/Audit lanes are doing.
//!    reclaim_all_inflight on Handoff lane shutdown recovers leaked slots.
//!
//! 6. No handler can access state it doesn't declare in its signature.
//!    Validated by: compiler rejects any handler that references a
//!    subsystem not passed as a parameter. dispatch/inbound.rs is the
//!    single wiring point — adding a new handler requires adding one
//!    match arm with explicit subsystem references.

pub mod state;
pub mod handoff;
pub mod audit;
pub mod data;
pub mod control;

use std::sync::Arc;

use tokio::sync::mpsc;

use crate::v4::audit::chain::LinkInput;
use crate::v4::handlers::HandlerError;
use crate::v4::io::encode::FrameEncoder;
use crate::v4::io::control_loop::Unidentified;
use crate::v4::io::lane_channels::{BulkFrame, LaneChannels};
use crate::v4::wire::frame_kind::FrameType;
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

use super::audit_merge::ChainInput;
use super::shared_state::SessionStateHandle;
use super::VerifiedFrame;

// ── LaneShutdown ────────────────────────────────────────────────

/// Returned when a channel is closed — the lane task must break.
#[must_use]
pub struct LaneShutdown;

// ── FrameLoop — commodity infrastructure ────────────────────────
//
// Owns only what ALL four lanes need unconditionally. Router and
// ConnectionInfo are NOT here — the Audit lane doesn't use them.
// Fields are private. handle_frame is the only frame-processing API.

pub(crate) struct FrameLoop {
    shared: SessionStateHandle,
    audit_tx: mpsc::Sender<ChainInput>,
    lane_channels: LaneChannels,
    encoder: Arc<FrameEncoder>,
    outbound: Vec<OutboundFrame>,
}

impl FrameLoop {
    pub fn new(
        shared: SessionStateHandle,
        audit_tx: mpsc::Sender<ChainInput>,
        lane_channels: LaneChannels,
        encoder: Arc<FrameEncoder>,
    ) -> Self {
        Self {
            shared,
            audit_tx,
            lane_channels,
            encoder,
            outbound: Vec::with_capacity(8),
        }
    }

    /// Shared state handle — for lane tasks that need to clone it
    /// (e.g., Control lane passes it to dispatch_control for handlers
    /// that write session_state).
    pub fn shared(&self) -> &SessionStateHandle {
        &self.shared
    }

    /// Encoder reference — used by lane-specific operations that need
    /// to encode outbound frames outside process_frame (e.g., Data
    /// lane FIN emission, Control lane sequenced outbound).
    pub fn encoder(&self) -> &Arc<FrameEncoder> {
        &self.encoder
    }

    /// Audit merge sender — used by lane tasks that need to send
    /// outbound audit LinkInputs outside process_frame (e.g., Control
    /// lane sequenced outbound, Data lane FIN emission).
    pub fn audit_tx(&self) -> &mpsc::Sender<ChainInput> {
        &self.audit_tx
    }

    /// Handle one inbound frame, the one per-frame path of every lane:
    /// split it into its parts, gate it on the session state, dispatch it,
    /// then emit its inbound audit link and every outbound frame.
    ///
    /// A refused frame (`HandlerError` not session-fatal) drops whatever
    /// its handler queued and answers the peer with a refusal carrying the
    /// error's failure code (`refusal`); the session continues. A
    /// session-fatal error answers with a CHANNEL_ERROR, which ends the
    /// peer's session, and ends the lane (`LaneExit::Fatal`). Either way
    /// the frame's inbound audit link is emitted: the peer chained it.
    ///
    /// The dispatch step is synchronous, so the frame's effects are all
    /// applied before the first `.await`.
    pub async fn handle_frame<F>(&mut self, frame: VerifiedFrame, dispatch: F) -> Result<(), LaneExit>
    where
        F: FnOnce(FrameParts<'_>, &mut Vec<OutboundFrame>) -> Result<(), HandlerError>,
    {
        // Stale output of a cancelled drain is discarded here.
        self.outbound.clear();
        let inbound_link = frame.audit_link;
        let refused = self.dispatch(&frame, dispatch).err();
        if let Some(error) = &refused {
            self.outbound.clear();
            if error.is_session_fatal() {
                tracing::error!(%error, session_seq = frame.envelope.session_seq, "session-fatal frame");
                self.outbound.extend(OutboundFrame::channel_error(error.failure_code(), &error.to_string()));
            } else {
                tracing::warn!(%error, session_seq = frame.envelope.session_seq, "frame refused");
                self.outbound.extend(refusal(&frame, error));
            }
        }
        self.drain_and_emit_audit(inbound_link).await.map_err(|LaneShutdown| LaneExit::Closed)?;
        match refused {
            Some(error) if error.is_session_fatal() => Err(LaneExit::Fatal(error)),
            _ => Ok(()),
        }
    }

    /// Gate then dispatch `frame`.
    fn dispatch<F>(&mut self, frame: &VerifiedFrame, dispatch: F) -> Result<(), HandlerError>
    where
        F: FnOnce(FrameParts<'_>, &mut Vec<OutboundFrame>) -> Result<(), HandlerError>,
    {
        let parts = FrameParts::of(frame)?;
        let session_state = self.shared.read().session_state;
        if !session_state.allows(parts.frame) {
            return Err(HandlerError::FrameDisallowedInState);
        }
        dispatch(parts, &mut self.outbound)
    }

    /// Encode `frame` and send its outbound audit link; its wire bytes,
    /// for the caller to send.
    async fn encode_and_chain(&self, frame: OutboundFrame) -> Result<(Lane, Vec<u8>), LaneShutdown> {
        let encoded = self.encoder.encode(frame);
        tracing::debug!(session_seq = encoded.session_seq, lane = ?encoded.lane, "frame_loop: outbound frame encoded");
        self.audit_tx.send(ChainInput::Outbound(encoded.link)).await.map_err(|_| LaneShutdown)?;
        Ok((encoded.lane, encoded.into_wire_bytes()))
    }

    /// Encode `frame`, send its outbound audit link, then its wire bytes on
    /// its lane's channel: the send path for every frame a lane originates.
    pub async fn emit(&mut self, frame: OutboundFrame) -> Result<(), LaneShutdown> {
        let (lane, wire) = self.encode_and_chain(frame).await?;
        self.lane_channels.send_with_retry(lane, wire).await.map_err(|_| LaneShutdown)
    }

    /// Like [`Self::emit`], but the wire bytes go on the bulk channel: a
    /// STREAM_FIN must follow its transfer's chunks, which take that
    /// channel.
    pub async fn emit_after_bulk(
        &self,
        frame: OutboundFrame,
        bulk_wire_tx: &crossbeam::channel::Sender<BulkFrame>,
    ) -> Result<(), LaneShutdown> {
        let (_, wire) = self.encode_and_chain(frame).await?;
        bulk_wire_tx.send(BulkFrame::Plain(wire)).map_err(|_| LaneShutdown)
    }

    /// Send `inbound_link`, then emit every queued outbound frame.
    async fn drain_and_emit_audit(&mut self, inbound_link: LinkInput) -> Result<(), LaneShutdown> {
        // Send inbound audit LinkInput — NEVER try_send
        if self.audit_tx.capacity() == 0 {
            crate::v4::bulk::counters::DIAG_AUDIT_TX_BACKPRESSURE
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tracing::warn!(
                session_seq = inbound_link.session_seq,
                "frame_loop: audit_tx backpressure — capacity at zero"
            );
        }
        tracing::trace!(
            session_seq = inbound_link.session_seq,
            "frame_loop: sending inbound audit link to audit_merge"
        );
        self.audit_tx
            .send(ChainInput::Inbound(inbound_link))
            .await
            .map_err(|_| LaneShutdown)?;

        for frame_out in std::mem::take(&mut self.outbound) {
            self.emit(frame_out).await?;
        }
        Ok(())
    }
}

/// Why a lane ended its loop.
#[derive(Debug)]
pub enum LaneExit {
    /// A channel the lane sends on is closed.
    Closed,
    /// A frame's effect could not be applied and the session cannot
    /// continue without it.
    Fatal(HandlerError),
}

// ── Frame parts ─────────────────────────────────────────────────

/// A verified frame split into what dispatch decides on.
#[derive(Debug, Clone, Copy)]
pub struct FrameParts<'a> {
    /// The frame's type, parsed once.
    pub frame: FrameType,
    /// The handler's payload: after the class and kind bytes, or the whole
    /// plaintext of a stream frame (whose header carries them).
    pub payload: &'a [u8],
    /// The frame's decrypted buffer, which `payload` is a view of: a
    /// handler that hands the application bytes slices them from it.
    pub buffer: &'a bytes::Bytes,
    pub header: Option<&'a crate::v4::codec::header::StreamHeaderInfo>,
    /// The frame's envelope session_seq: its place in the peer's send
    /// order.
    pub session_seq: u64,
    /// An AUDIT_REPLAY's verified links (`VerifiedFrame::replayed`).
    pub replayed: Option<&'a Arc<[LinkInput]>>,
}

impl<'a> FrameParts<'a> {
    /// Split `frame` by the type the read task identified it as
    /// (`control_loop::identify`).
    ///
    /// # Errors
    ///
    /// `Codec` when a frame without a header is shorter than its class and
    /// kind; `ClassUnknown` or `KindUnknown` for bytes naming no frame
    /// type; `LaneMismatch` for a stream header naming another class.
    pub fn of(frame: &'a VerifiedFrame) -> Result<Self, HandlerError> {
        let frame_type = frame.frame_type?;
        let payload = match (&frame.header, &frame.plaintext[..]) {
            // A stream frame's class and kind are in its header.
            (Some(_), whole) => whole,
            (None, [_, _, payload @ ..]) => payload,
            (None, short) => return Err(Unidentified::Truncated { remaining: short.len() }.into()),
        };
        Ok(Self {
            frame: frame_type,
            payload,
            buffer: &frame.plaintext,
            header: frame.header.as_ref(),
            session_seq: frame.envelope.session_seq,
            replayed: frame.replayed.as_ref(),
        })
    }
}

/// The peer's answer to a refused `frame`, carrying the error's failure
/// code: a STREAM_NACK naming the chunk for a stream frame, a CHANNEL_NACK
/// naming the frame's session sequence otherwise. Neither ends the session.
fn refusal(frame: &VerifiedFrame, error: &HandlerError) -> Option<OutboundFrame> {
    match &frame.header {
        Some(h) => stream_nack(h.stream_id, h.chunk_index, error),
        None => {
            let detail = error.to_string();
            // Naming the refused datagram's message id lets its sender's
            // waiter resolve at once; any other frame is named by its
            // session sequence alone (the nil id).
            let rejected_message_id = FrameParts::of(frame)
                .ok()
                .and_then(|parts| match parts.frame {
                    FrameType::Datagram(kind) => {
                        crate::v4::codec::datagram::message_id(kind, parts.payload).ok().flatten()
                    }
                    FrameType::Channel(_) | FrameType::Stream(_) | FrameType::Audit(_) | FrameType::Handoff(_) => None,
                })
                .unwrap_or_else(uuid::Uuid::nil);
            let nack = crate::v4::codec::channel::nack::NackPayload {
                reason_code: error.failure_code(),
                rejected_message_id,
                session_seq_rejected: frame.envelope.session_seq,
                detail,
            };
            let payload = Payload::try_write(|buf| crate::v4::codec::channel::nack::encode(&nack, buf)).ok()?;
            Some(OutboundFrame::Channel { kind: crate::v4::wire::frame_kind::ChannelKind::Nack, payload })
        }
    }
}

/// A STREAM_NACK refusing chunk `chunk_index` of `stream_id` with
/// `error`'s failure code.
pub(crate) fn stream_nack(stream_id: u8, chunk_index: u32, error: &HandlerError) -> Option<OutboundFrame> {
    OutboundFrame::stream_nack(stream_id, chunk_index, error.failure_code(), error.to_string()).ok()
}
