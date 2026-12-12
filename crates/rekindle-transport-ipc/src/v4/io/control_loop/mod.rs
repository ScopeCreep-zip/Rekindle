//! Connection control loop — per-lane task architecture.
//!
//! Each connection spawns 4 lane tasks + 1 audit merge task:
//!
//! ```text
//! read task (io_uring or blocking reads, io::backend)
//!   ├─► lane::control::run  — Channel + Datagram, heartbeat, lifecycle
//!   ├─► lane::data::run     — Stream, bulk decrypt, transfer credit
//!   ├─► lane::audit::run    — Audit
//!   └─► lane::handoff::run  — Streaming (arena, DMA-BUF)
//!         │
//!         └─► audit_merge::run — collects LinkInputs, maintains chains
//! ```
//!
//! Invariant: no lane task calls any blocking function. Every channel
//! send is tokio mpsc `.send().await`. Crossbeam channels are used
//! ONLY by rayon workers (OS threads) and the write task.

pub(crate) mod audit_reorder;
pub(crate) mod audit_merge;
pub(crate) mod heartbeat;
pub(crate) mod util;
pub(crate) mod shared_state;
pub(crate) mod lane;

use crate::v4::stream::flow_control::{EndHeld, HeldBuf};
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::frame_class::FrameClass;
use crate::v4::wire::frame_kind::{ChannelKind, FrameType, UnknownFrameType};
use crate::v4::wire::lane::Lane;

use super::read_task::SessionOutcome;

impl VerifiedFrame {
    /// The lane task that handles the frame: its type's processing lane
    /// when the envelope's lane carries that type, the envelope's lane
    /// otherwise, whose dispatch refuses it.
    #[must_use]
    pub fn processing_lane(&self) -> Lane {
        match self.frame_type {
            Ok(frame) if frame.wire_lane() == self.envelope.lane => frame.processing_lane(),
            Ok(_) | Err(_) => self.envelope.lane,
        }
    }

    /// Whether the Control lane handles the frame as a key rotation's
    /// (ROTATE_INIT, ROTATE_COMMIT): the read task then waits for that
    /// lane's answer (`io::epoch_gate`), and that lane gives one.
    #[must_use]
    pub fn is_rotation(&self) -> bool {
        matches!(
            self.frame_type,
            Ok(FrameType::Channel(ChannelKind::RotateInit | ChannelKind::RotateCommit))
        ) && self.processing_lane() == Lane::Control
    }
}

// ── Public types — contract between read task and lane tasks ────

/// Why a verified frame's bytes name no frame type its lane carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unidentified {
    /// A frame without a stream header is shorter than its class and kind
    /// bytes: `remaining` bytes of plaintext.
    Truncated { remaining: usize },
    /// The class and kind bytes name no frame type.
    Unknown(UnknownFrameType),
    /// A stream header (the Data lane's) names a frame of another class.
    HeaderClass(FrameType),
}

/// The type of a decoded frame: from its stream header on the Data lane,
/// from its first two plaintext bytes elsewhere. The one place a frame's
/// bytes become its [`FrameType`].
///
/// # Errors
///
/// [`Unidentified`] when the bytes name no type.
pub fn identify(
    header: Option<&crate::v4::codec::header::StreamHeaderInfo>,
    plaintext: &[u8],
) -> Result<FrameType, Unidentified> {
    match header {
        Some(h) if h.frame_class == FrameClass::Stream => Ok(FrameType::Stream(h.frame_kind)),
        // The header's kind byte was read as a stream kind, so only its
        // class can name the type the sender claimed.
        Some(h) => Err(FrameType::parse(h.frame_class as u8, h.frame_kind as u8)
            .map_or_else(Unidentified::Unknown, Unidentified::HeaderClass)),
        None => match plaintext {
            [class, kind, ..] => FrameType::parse(*class, *kind).map_err(Unidentified::Unknown),
            short => Err(Unidentified::Truncated { remaining: short.len() }),
        },
    }
}

pub struct VerifiedFrame {
    pub envelope_bytes: [u8; ENVELOPE_LEN],
    pub envelope: crate::v4::codec::envelope::EnvelopeInfo,
    pub header: Option<crate::v4::codec::header::StreamHeaderInfo>,
    /// The frame's type ([`identify`]), read once by the read task: it
    /// chooses the lane that handles the frame, and that lane dispatches
    /// on it.
    pub frame_type: Result<FrameType, Unidentified>,
    /// The frame's decrypted buffer. What a handler delivers to the
    /// application is a view of it, not a copy.
    pub plaintext: bytes::Bytes,
    /// The frame's inbound audit link (`LinkInput::of_frame`), taken by the
    /// read task while the wire bytes are in cache.
    pub audit_link: crate::v4::audit::chain::LinkInput,
}


/// Inbound bulk delivery, from the Data lane to the application's bulk
/// channel: a transfer's chunks in index order, then exactly one end,
/// `Complete` or `Failed`. Between its chunks and its end a transfer may
/// be `Suspended`, any number of times: its chunks then go on from where
/// they stopped, on whichever stream its sender continues it, or its end
/// is `Failed` when nobody continues it in time.
///
/// The channel has no capacity of its own, so the Data lane never waits
/// on the application; what it holds is bounded by what each signal
/// carries. A chunk is held against its sender's credit until dropped
/// (`stream::flow_control`), so no more are queued than the session's
/// window and the early chunks of its streams; an end counts against the
/// transfers the session opens until it is dropped
/// (`config::Queues::inbound_transfers`).
pub enum BulkDataSignal {
    /// A chunk of the transfer `transfer_id`, announced as
    /// `announced_bytes` in all: what its application needs to make room
    /// for the whole of it once. A transfer continued after a suspension
    /// goes on at the chunk after the last it delivered, and its stream
    /// may be another than before.
    Chunk { stream_id: u8, transfer_id: uuid::Uuid, chunk_index: u32, announced_bytes: u64, data: HeldBuf },
    Complete { stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32, end: EndHeld },
    /// The transfer was interrupted (its sender stopped, or the session
    /// ended) and is kept for its sender to continue: `held` is what was
    /// delivered of it, which its application keeps to have the transfer
    /// when it completes. Not an end: the transfer's chunks go on, or its
    /// `Failed` follows.
    Suspended { stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held },
    /// The transfer ended without completing; the chunks delivered for it
    /// are not the transfer.
    Failed { stream_id: u8, transfer_id: uuid::Uuid, reason: &'static str, end: EndHeld },
}

impl BulkDataSignal {
    /// The stream whose transfer the signal is a step of.
    #[must_use]
    pub fn stream_id(&self) -> u8 {
        match self {
            Self::Chunk { stream_id, .. }
            | Self::Complete { stream_id, .. }
            | Self::Suspended { stream_id, .. }
            | Self::Failed { stream_id, .. } => *stream_id,
        }
    }
}

/// Write task error.
#[derive(Debug)]
pub enum WriteError {
    Io(std::io::Error),
}

impl From<std::io::Error> for WriteError {
    fn from(e: std::io::Error) -> Self { Self::Io(e) }
}

// ── Per-lane inbound channels for read task demux ──────────────

/// The read task's ends of the lanes' inbound channels. Every lane learns
/// that the read task has ended the same way, by its channel closing after
/// the last frame; why it ended is the Control lane's to judge, and is
/// left for it in `ended` before the channels close.
pub struct LaneInboundChannels {
    pub control_tx: tokio::sync::mpsc::Sender<VerifiedFrame>,
    pub data_tx: tokio::sync::mpsc::Sender<VerifiedFrame>,
    pub audit_tx: tokio::sync::mpsc::Sender<VerifiedFrame>,
    pub handoff_tx: tokio::sync::mpsc::Sender<VerifiedFrame>,
    /// Why the read task ended, when the reason is the session's.
    pub ended: tokio::sync::oneshot::Sender<SessionOutcome>,
}

pub struct LaneInboundReceivers {
    pub control_rx: LaneInbox,
    pub data_rx: LaneInbox,
    pub audit_rx: LaneInbox,
    pub handoff_rx: LaneInbox,
    /// Why the read task ended: there by the time the Control lane's inbox
    /// has closed, or never (the read task ended because a lane did).
    pub read_ended: tokio::sync::oneshot::Receiver<SessionOutcome>,
}

/// A lane's end of its inbound channel. Taking a frame makes room in the
/// channel, and the lane ending closes it: the read task, which may hold
/// frames for the lane or wait on it, is told of both (`io::wake`).
pub struct LaneInbox {
    frames: tokio::sync::mpsc::Receiver<VerifiedFrame>,
    wake: std::sync::Arc<super::wake::ReadWake>,
}

impl LaneInbox {
    /// The next of the lane's frames; `None` once the read task has ended
    /// and every frame it delivered is taken. Cancel-safe: nothing is
    /// awaited after the frame is taken.
    pub async fn recv(&mut self) -> Option<VerifiedFrame> {
        let signal = self.frames.recv().await;
        self.wake.raise();
        signal
    }

    /// Whether no frame waits to be taken now. The read task may deliver
    /// one the next instant: this says what the lane has in hand, not
    /// what the peer has sent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

impl Drop for LaneInbox {
    fn drop(&mut self) {
        // Closed first, so the read task woken by the raise finds it so.
        self.frames.close();
        self.wake.raise();
    }
}

/// The four lanes' inbound channels, each of its depth in `opened`
/// (`config::Queues::opened`); `wake` is the read task's.
pub(crate) fn create_lane_inbound_channels(
    wake: &std::sync::Arc<super::wake::ReadWake>,
    opened: crate::v4::config::PerLane,
) -> (LaneInboundChannels, LaneInboundReceivers) {
    let channel = |capacity| {
        let (tx, frames) = tokio::sync::mpsc::channel(capacity);
        (tx, LaneInbox { frames, wake: std::sync::Arc::clone(wake) })
    };
    let (control_tx, control_rx) = channel(opened.control);
    let (data_tx, data_rx) = channel(opened.data);
    let (audit_tx, audit_rx) = channel(opened.audit);
    let (handoff_tx, handoff_rx) = channel(opened.handoff);
    let (ended, read_ended) = tokio::sync::oneshot::channel();

    (
        LaneInboundChannels { control_tx, data_tx, audit_tx, handoff_tx, ended },
        LaneInboundReceivers { control_rx, data_rx, audit_rx, handoff_rx, read_ended },
    )
}
