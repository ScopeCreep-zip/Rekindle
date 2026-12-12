//! Per-lane task module — four concrete run functions, one FrameLoop commodity.
//!
//! # Architecture
//!
//! ```text
//! read task (std::thread, io_uring or blocking reads, io::backend)
//!   ├─► control::run  — Channel (0x01) + Datagram (0x03), heartbeat, lifecycle
//!   ├─► data::run     — Stream (0x02), bulk decrypt, transfer credit
//!   ├─► audit::run    — Audit (0x04)
//!   └─► handoff::run  — Handoff/Streaming (0x05)
//!         │
//!         └─► audit_merge::run — collects LinkInputs, maintains chains
//! ```
//!
//! Each lane task owns its subsystem state exclusively. No sharing, no
//! locking on the per-frame hot path. The one cross-lane state, the
//! session's, is in `SharedSessionState` behind a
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
//! all reads on one socket. The read task (single OS thread, on either
//! backend) is the throughput ceiling. Lane sharding eliminates the PROCESSING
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
//!    Validated by: Control lane moves the session to Draining in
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
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::codec::channel::error::Cause;
use crate::v4::handlers::HandlerError;
use crate::v4::io::encode::FrameEncoder;
use crate::v4::io::control_loop::Unidentified;
use crate::v4::io::lane_channels::{LaneChannels, Sealed};
use crate::v4::session::state::SessionState;
use crate::v4::wire::frame_kind::FrameType;
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::{OutboundFrame, Queued};

use super::audit_merge::ChainInput;
use super::shared_state::SessionStateHandle;
use super::VerifiedFrame;

// ── LaneShutdown ────────────────────────────────────────────────

/// Why a lane cannot go on sending: the lane task must end.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneShutdown {
    /// A channel the lane sends on is closed: the audit chains, the write
    /// task, or the application's delivery has gone.
    Closed,
    /// The write task took nothing from `Lane`'s channel within the send
    /// stall deadline (`config::Deadlines::send_stall`): the peer has
    /// stopped reading.
    Stalled(Lane),
}

impl LaneShutdown {
    /// What a failed send to the write task on `lane` means for the lane.
    pub(crate) fn of_send(error: &crate::v4::io::lane_channels::SendError, lane: Lane) -> Self {
        use crate::v4::io::lane_channels::SendError;
        match error {
            SendError::Stalled => Self::Stalled(lane),
            SendError::ChannelClosed => Self::Closed,
        }
    }

    /// How the session ends when a lane ends this way.
    #[must_use]
    pub fn outcome(self) -> crate::v4::io::read_task::SessionOutcome {
        use crate::v4::io::read_task::SessionOutcome;
        match self {
            Self::Closed => SessionOutcome::ConnectionLost,
            Self::Stalled(lane) => SessionOutcome::SendStalled { lane },
        }
    }
}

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
    /// Where a refused frame is counted (`frames_refused`).
    counters: Arc<BulkCounters>,
    outbound: Vec<OutboundFrame>,
}

impl FrameLoop {
    pub fn new(
        shared: SessionStateHandle,
        audit_tx: mpsc::Sender<ChainInput>,
        lane_channels: LaneChannels,
        encoder: Arc<FrameEncoder>,
        counters: Arc<BulkCounters>,
    ) -> Self {
        Self {
            shared,
            audit_tx,
            lane_channels,
            encoder,
            counters,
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
    /// to encode outbound frames outside process_frame (e.g., Control
    /// lane sequenced outbound).
    pub fn encoder(&self) -> &Arc<FrameEncoder> {
        &self.encoder
    }

    /// Audit merge sender — used by lane tasks that need to send
    /// audit LinkInputs outside process_frame (e.g., Control lane
    /// sequenced outbound, the Data lane's chunks).
    pub fn audit_tx(&self) -> &mpsc::Sender<ChainInput> {
        &self.audit_tx
    }

    /// Handle one inbound frame, the one per-frame path of every lane:
    /// split it into its parts, gate it on the session state, dispatch it,
    /// then emit its inbound audit link and every outbound frame.
    ///
    /// A refused frame (`HandlerError` not session-fatal) drops whatever
    /// its handler queued and answers the peer with a refusal carrying the
    /// error's failure code: a STREAM_NACK naming the transfer and the
    /// chunk for a stream frame, otherwise a CHANNEL_NACK naming the frame and, when it is a
    /// delivery, its number (`delivery`, which only the Control lane has
    /// to give); the session continues, and the refusal is counted
    /// (`BulkCounters::frames_refused`). A frame a session does not take
    /// while it is closing or closed is not applied and not answered
    /// (`Handled::Unanswered`): a closing end sends its close and nothing
    /// else. A session-fatal error
    /// answers with a CHANNEL_ERROR naming the frame, which ends the
    /// peer's session, and ends the lane (`LaneExit::Fatal`). Either way
    /// the frame's inbound audit link is emitted: the peer chained it.
    ///
    /// The dispatch step is synchronous, so the frame's effects are all
    /// applied before the first `.await`.
    pub async fn handle_frame<F>(
        &mut self,
        frame: VerifiedFrame,
        delivery: Option<std::num::NonZeroU64>,
        dispatch: F,
    ) -> Result<Handled, LaneExit>
    where
        F: FnOnce(FrameParts<'_>, &mut Vec<OutboundFrame>) -> Result<(), HandlerError>,
    {
        // Stale output of a cancelled drain is discarded here.
        self.outbound.clear();
        let inbound_link = frame.audit_link;
        let cause = Cause { session_seq: frame.envelope.session_seq, frame: frame.frame_type.ok() };
        // The session closed while the frame waited in this lane's inbox:
        // the Control lane completed the close, and this lane has not yet
        // been told to end. Nobody is left to apply the frame.
        let refused = if self.shared.read().session_state.is_terminal() {
            Some(HandlerError::FrameDisallowedInState)
        } else {
            self.dispatch(&frame, dispatch).err()
        };
        let mut unanswered = false;
        if let Some(error) = &refused {
            self.outbound.clear();
            if error.is_session_fatal() {
                tracing::error!(%error, frame = ?cause.frame, session_seq = cause.session_seq, "session-fatal frame");
                self.outbound.push(error.channel_error(cause));
            } else if self.shared.read().session_state != SessionState::Established {
                // A closing end sends what its close needs and nothing
                // else: a frame that crossed the close on the wire is not
                // applied and not answered. It is no fault of its sender,
                // which sent it to a session still open.
                tracing::debug!(%error, frame = ?cause.frame, session_seq = cause.session_seq, "frame met the session closing: not applied, not answered");
                unanswered = true;
            } else {
                tracing::warn!(%error, frame = ?cause.frame, session_seq = cause.session_seq, "frame refused");
                self.counters.event(&self.counters.frames_refused);
                self.outbound.push(match &frame.header {
                    // A stream frame's payload is its whole plaintext.
                    Some(h) => {
                        let transfer_id = crate::v4::codec::stream::transfer_id(h.frame_kind, &frame.plaintext);
                        error.stream_nack(h.stream_id, transfer_id, h.chunk_index)
                    }
                    None => error.nack(delivery, cause),
                });
            }
        }
        self.drain_and_emit_audit(inbound_link).await.map_err(LaneExit::Shutdown)?;
        match refused {
            Some(error) if error.is_session_fatal() => Err(LaneExit::Fatal(error)),
            Some(_) if unanswered => Ok(Handled::Unanswered),
            Some(_) => Ok(Handled::Refused),
            None => Ok(Handled::Applied),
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
        self.audit_tx.send(ChainInput::Outbound(encoded.link)).await.map_err(|_| LaneShutdown::Closed)?;
        Ok((encoded.lane, encoded.into_wire_bytes()))
    }

    /// Encode `frame`, send its outbound audit link, then its wire bytes on
    /// its lane's channel: the send path for every frame a lane originates.
    pub async fn emit(&self, frame: OutboundFrame) -> Result<(), LaneShutdown> {
        let closes = closes(&frame);
        let (lane, wire) = self.encode_and_chain(frame).await?;
        self.to_write_task(lane, sealed(Sealed::of_lane(wire), closes)).await
    }

    /// [`Self::emit`] for a frame the application queued: its packet
    /// carries the frame's share of the send window to the write task.
    pub async fn emit_queued(&self, queued: Queued) -> Result<(), LaneShutdown> {
        let closes = closes(&queued.frame);
        let (lane, wire) = self.encode_and_chain(queued.frame).await?;
        self.to_write_task(lane, sealed(Sealed::charged(wire, queued.charge), closes)).await
    }

    /// Hand `packet` to the write task on `lane`'s channel, waiting for
    /// room in it.
    async fn to_write_task(&self, lane: Lane, packet: Sealed) -> Result<(), LaneShutdown> {
        self.lane_channels.send_when_room(lane, packet).await.map_err(|error| LaneShutdown::of_send(&error, lane))
    }

    /// Send `inbound_link`, then emit every queued outbound frame.
    async fn drain_and_emit_audit(&mut self, inbound_link: LinkInput) -> Result<(), LaneShutdown> {
        // Send inbound audit LinkInput — NEVER try_send
        if self.audit_tx.capacity() == 0 {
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
            .map_err(|_| LaneShutdown::Closed)?;

        // The buffer is taken for the drain and put back emptied, so the
        // room it has grown to serves the next frame. After a failed send
        // the rest is dropped unsent: the lane is ending.
        let mut outbound = std::mem::take(&mut self.outbound);
        let mut sent = Ok(());
        for frame in outbound.drain(..) {
            if sent.is_ok() {
                sent = self.emit(frame).await;
            }
        }
        self.outbound = outbound;
        sent
    }
}

/// Whether `frame` is the session's GOODBYE, which the write task writes
/// after everything queued before it (`lane_channels::Sealed::closing`).
fn closes(frame: &OutboundFrame) -> bool {
    frame.frame_type() == FrameType::Channel(crate::v4::wire::frame_kind::ChannelKind::Goodbye)
}

/// `packet`, as the GOODBYE when `closes`.
fn sealed(packet: Sealed, closes: bool) -> Sealed {
    if closes { packet.closing() } else { packet }
}

/// What became of a frame its lane handled and goes on after.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    /// Its effect is applied.
    Applied,
    /// It was refused, and its sender told.
    Refused,
    /// It met the session closing or closed and was not taken: not
    /// applied, and its sender not told.
    Unanswered,
}

/// Why a lane ended its loop.
#[derive(Debug)]
pub enum LaneExit {
    /// The lane cannot go on sending.
    Shutdown(LaneShutdown),
    /// A frame's effect could not be applied and the session cannot
    /// continue without it.
    Fatal(HandlerError),
}

impl LaneExit {
    /// How the session ends when a lane ends this way.
    #[must_use]
    pub fn outcome(self) -> crate::v4::io::read_task::SessionOutcome {
        use crate::v4::io::read_task::SessionOutcome;
        match self {
            Self::Shutdown(shutdown) => shutdown.outcome(),
            Self::Fatal(error) => SessionOutcome::HandlerFatal { code: error.failure_code(), detail: error.to_string() },
        }
    }
}

/// Why a lane other than Control ended, when the reason is its own: a
/// frame it could not apply, a channel it sends on gone, a worker's
/// failure. `None` when it ended because the read task did, which the
/// Control lane, told how, judges. A reason given here is the session's
/// (`io::connection::spawn_lanes`): the Control lane ends the session
/// with it, and the application is told it.
pub type LaneEnd = Option<crate::v4::io::read_task::SessionOutcome>;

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
        })
    }
}

