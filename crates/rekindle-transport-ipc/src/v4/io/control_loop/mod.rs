//! Connection control loop — per-lane task architecture.
//!
//! Each connection spawns 4 lane tasks + 1 audit merge task:
//!
//! ```text
//! read task (io_uring)
//!   ├─► lane::control::run  — Channel + Datagram, heartbeat, lifecycle
//!   ├─► lane::data::run     — Stream, bulk decrypt, FIN tracking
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
pub(crate) mod fin;
pub(crate) mod heartbeat;
pub(crate) mod util;
pub(crate) mod shared_state;
pub(crate) mod lane;

use crate::v4::io::lane_channels::PlaintextBuf;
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
    /// The links of the packets an AUDIT_REPLAY carries, each verified by
    /// the read task, which alone holds the keys
    /// (`audit::replay::verified_links`); none for every other frame.
    pub replayed: Option<std::sync::Arc<[crate::v4::audit::chain::LinkInput]>>,
}

pub enum ReadSignal {
    Frame(VerifiedFrame),
    Finished(SessionOutcome),
}

/// Inbound bulk delivery, from the Data lane to the application's bulk
/// channel: a transfer's chunks in index order, then exactly one end,
/// `Complete` or `Failed`.
pub enum BulkDataSignal {
    Chunk { stream_id: u8, chunk_index: u32, data: PlaintextBuf },
    Complete { stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32 },
    /// The transfer ended without completing; the chunks delivered for it
    /// are not the transfer.
    Failed { stream_id: u8, transfer_id: uuid::Uuid, reason: &'static str },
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

pub const CONTROL_CHANNEL_CAPACITY: usize = 64;
pub const DATA_CHANNEL_CAPACITY: usize = 256;
pub const AUDIT_CHANNEL_CAPACITY: usize = 64;
pub const HANDOFF_CHANNEL_CAPACITY: usize = 1024;

pub struct LaneInboundChannels {
    pub control_tx: tokio::sync::mpsc::Sender<ReadSignal>,
    pub data_tx: tokio::sync::mpsc::Sender<ReadSignal>,
    pub audit_tx: tokio::sync::mpsc::Sender<ReadSignal>,
    pub handoff_tx: tokio::sync::mpsc::Sender<ReadSignal>,
}

pub struct LaneInboundReceivers {
    pub control_rx: LaneInbox,
    pub data_rx: LaneInbox,
    pub audit_rx: LaneInbox,
    pub handoff_rx: LaneInbox,
}

/// A lane's end of its inbound channel. Taking a frame makes room in the
/// channel, and the lane ending closes it: the read task, which may hold
/// frames for the lane or wait on it, is told of both (`io::wake`).
pub struct LaneInbox {
    frames: tokio::sync::mpsc::Receiver<ReadSignal>,
    wake: std::sync::Arc<super::wake::ReadWake>,
}

impl LaneInbox {
    /// The next of the lane's frames, or the read task's end; `None` once
    /// the read task has gone. Cancel-safe: nothing is awaited after the
    /// frame is taken.
    pub async fn recv(&mut self) -> Option<ReadSignal> {
        let signal = self.frames.recv().await;
        self.wake.raise();
        signal
    }
}

impl Drop for LaneInbox {
    fn drop(&mut self) {
        // Closed first, so the read task woken by the raise finds it so.
        self.frames.close();
        self.wake.raise();
    }
}

/// The four lanes' inbound channels; `wake` is the read task's.
pub(crate) fn create_lane_inbound_channels(wake: &std::sync::Arc<super::wake::ReadWake>) -> (LaneInboundChannels, LaneInboundReceivers) {
    let channel = |capacity| {
        let (tx, frames) = tokio::sync::mpsc::channel(capacity);
        (tx, LaneInbox { frames, wake: std::sync::Arc::clone(wake) })
    };
    let (control_tx, control_rx) = channel(CONTROL_CHANNEL_CAPACITY);
    let (data_tx, data_rx) = channel(DATA_CHANNEL_CAPACITY);
    let (audit_tx, audit_rx) = channel(AUDIT_CHANNEL_CAPACITY);
    let (handoff_tx, handoff_rx) = channel(HANDOFF_CHANNEL_CAPACITY);

    (
        LaneInboundChannels { control_tx, data_tx, audit_tx, handoff_tx },
        LaneInboundReceivers { control_rx, data_rx, audit_rx, handoff_rx },
    )
}
