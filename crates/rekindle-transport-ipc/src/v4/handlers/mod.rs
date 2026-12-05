//! Layer 4: Handlers — one function per FrameKind.
//!
//! Each handler takes explicit subsystem parameters and an
//! `&mut Vec<OutboundFrame>` for outbound responses. No god object.
//! dispatch/inbound.rs is the single wiring point that passes the
//! correct subsystem references to each handler.

pub mod channel;
pub mod stream;
pub mod datagram;
pub mod audit;
pub mod streaming;

use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::{FrameType, UnknownFrameType};
use crate::v4::wire::lane::Lane;

/// Errors returned by handlers. The dispatch layer maps these to
/// NACK/ERROR frames and pushes them to the outbound queue.
#[derive(Debug)]
pub enum HandlerError {
    FrameDisallowedInState,
    ClearanceInsufficient,
    StreamAlreadyOpen(u8),
    StreamIdExhausted,
    StreamNotFound(u8),
    TransferIdUnknown(uuid::Uuid),
    ResumeWindowExpired,
    AuditAnchorMismatch,
    ContentAnchorMismatch,
    ContentHashMismatch,
    DedupCacheMiss,
    DedupClearanceInsufficient,
    PendingRequestsExhausted,
    SubscriptionQuotaExhausted,
    BackpressureExhausted,
    CreditExhausted,
    NonceMismatch,
    NoPendingPing,
    /// The frame's payload does not decode.
    Codec(crate::v4::codec::CodecError),
    /// The peer's rotation frame is not valid for the rotation in progress.
    Rotation(crate::v4::session::rotation::RotationError),
    /// The rotated epoch's keys cannot be built.
    KeyDerivation(crate::v4::codec::aead::AeadError),
    /// An internal queue the frame's effect must reach is full; the
    /// session cannot continue without it.
    QueueFull { queue: &'static str },
    /// The frame's class byte names no frame class.
    ClassUnknown(u8),
    /// The frame's kind byte names no kind of its class.
    KindUnknown { class: crate::v4::wire::frame_class::FrameClass, kind: u8 },
    /// The frame reached a lane that does not carry its type.
    LaneMismatch { frame: FrameType, lane: Lane },
    /// The application did not take the delivery (`router::Refused`).
    Refused(FailureCode),
    /// A stream frame arrived without its stream header.
    MissingStreamHeader,
    /// A shared-memory arena the frame names is not set up.
    ArenaUnknown { arena_id: u8 },
    /// A SharedMemRef does not match its arena's slot state (generation,
    /// bounds or digest).
    SharedMemRefInvalid { arena_id: u8, slot: u16 },
    /// A DmaBufRef's descriptors are not the next on the sidechannel.
    DescriptorMissing { payload_id: u8 },
    /// The peer's audit chain (checkpoint or proof) disagrees with ours.
    AuditChainDivergence,
    /// The peer's AUDIT_GAP names `missing` sequences no longer retained:
    /// its chain can never be completed.
    GapUnfillable { missing: usize },
}

impl From<crate::v4::codec::CodecError> for HandlerError {
    fn from(error: crate::v4::codec::CodecError) -> Self {
        Self::Codec(error)
    }
}

impl From<crate::v4::router::Refused> for HandlerError {
    fn from(refused: crate::v4::router::Refused) -> Self {
        Self::Refused(refused.0)
    }
}

impl From<crate::v4::io::control_loop::Unidentified> for HandlerError {
    fn from(unidentified: crate::v4::io::control_loop::Unidentified) -> Self {
        use crate::v4::io::control_loop::Unidentified;
        match unidentified {
            Unidentified::Truncated { remaining } => {
                Self::Codec(crate::v4::codec::CodecError::Truncated { field: "frame_class_kind", needed: 2, remaining })
            }
            Unidentified::Unknown(unknown) => unknown.into(),
            Unidentified::HeaderClass(frame) => Self::LaneMismatch { frame, lane: Lane::Data },
        }
    }
}

impl From<UnknownFrameType> for HandlerError {
    fn from(unknown: UnknownFrameType) -> Self {
        match unknown {
            UnknownFrameType::Class(class) => Self::ClassUnknown(class),
            UnknownFrameType::Kind { class, kind } => Self::KindUnknown { class, kind },
        }
    }
}

impl std::fmt::Display for HandlerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Codec(error) => write!(f, "malformed payload: {error}"),
            Self::Rotation(error) => write!(f, "key rotation refused: {error}"),
            Self::KeyDerivation(error) => write!(f, "rotated keys cannot be built: {error}"),
            Self::QueueFull { queue } => write!(f, "{queue} queue full"),
            Self::ClassUnknown(class) => write!(f, "unknown frame class 0x{class:02x}"),
            Self::KindUnknown { class, kind } => write!(f, "unknown {class:?} kind 0x{kind:02x}"),
            Self::LaneMismatch { frame, lane } => write!(f, "{frame:?} does not belong on the {lane:?} lane"),
            Self::Refused(code) => write!(f, "the application refused the delivery: {code:?}"),
            Self::MissingStreamHeader => f.write_str("stream frame without its header"),
            Self::ArenaUnknown { arena_id } => write!(f, "no arena {arena_id}"),
            Self::SharedMemRefInvalid { arena_id, slot } => {
                write!(f, "shared memory ref to arena {arena_id} slot {slot} does not validate")
            }
            Self::DescriptorMissing { payload_id } => write!(f, "the descriptors of DMA-BUF {payload_id} were not sent before it"),
            Self::GapUnfillable { missing } => write!(f, "{missing} gap sequences are no longer retained"),
            Self::StreamAlreadyOpen(stream) => write!(f, "stream {stream} already open"),
            Self::StreamNotFound(stream) => write!(f, "stream {stream} not open"),
            Self::TransferIdUnknown(transfer) => write!(f, "transfer {transfer} unknown"),
            other => write!(f, "{:?}", other.failure_code()),
        }
    }
}

impl std::error::Error for HandlerError {}

impl HandlerError {
    /// Whether the session cannot continue after this error: a frame's
    /// effect that keeps the audit chain or the keys consistent was lost.
    #[must_use]
    pub fn is_session_fatal(&self) -> bool {
        matches!(
            self,
            Self::Rotation(_)
                | Self::KeyDerivation(_)
                | Self::QueueFull { .. }
                | Self::AuditChainDivergence
                | Self::GapUnfillable { .. }
        )
    }

    /// Map to the wire-level failure code for CHANNEL_NACK / CHANNEL_ERROR.
    pub fn failure_code(&self) -> FailureCode {
        match self {
            Self::FrameDisallowedInState => FailureCode::FrameDisallowedInState,
            Self::ClearanceInsufficient => FailureCode::ClearanceInsufficient,
            Self::StreamAlreadyOpen(_) => FailureCode::StreamAlreadyOpen,
            Self::StreamIdExhausted => FailureCode::StreamIdExhausted,
            Self::StreamNotFound(_) => FailureCode::FrameDisallowedInState,
            Self::TransferIdUnknown(_) => FailureCode::TransferIdUnknown,
            Self::ResumeWindowExpired => FailureCode::ResumeWindowExpired,
            Self::AuditAnchorMismatch => FailureCode::AuditAnchorMismatch,
            Self::ContentAnchorMismatch => FailureCode::ContentAnchorMismatch,
            Self::ContentHashMismatch => FailureCode::ContentHashMismatch,
            Self::DedupCacheMiss => FailureCode::DedupCacheMiss,
            Self::DedupClearanceInsufficient => FailureCode::DedupClearanceInsufficient,
            Self::PendingRequestsExhausted => FailureCode::PendingRequestsExhausted,
            Self::SubscriptionQuotaExhausted => FailureCode::SubscriptionQuotaExhausted,
            Self::BackpressureExhausted => FailureCode::BackpressureExhausted,
            Self::CreditExhausted => FailureCode::BudgetExhausted,
            Self::NonceMismatch => FailureCode::ReplayDetected,
            Self::NoPendingPing => FailureCode::HeartbeatTimeout,
            Self::Codec(_) => FailureCode::FrameMalformed,
            Self::Rotation(_) | Self::KeyDerivation(_) => FailureCode::KeyRotationAborted,
            Self::QueueFull { .. } => FailureCode::BackpressureExhausted,
            Self::ClassUnknown(_) => FailureCode::FrameClassUnknown,
            Self::KindUnknown { .. } => FailureCode::FrameKindUnknown,
            Self::LaneMismatch { .. } => FailureCode::FrameClassLaneMismatch,
            Self::Refused(code) => *code,
            Self::MissingStreamHeader => FailureCode::FrameMalformed,
            Self::ArenaUnknown { .. } | Self::SharedMemRefInvalid { .. } | Self::DescriptorMissing { .. } => {
                FailureCode::FrameDisallowedInState
            }
            Self::AuditChainDivergence => FailureCode::AuditChainDivergence,
            Self::GapUnfillable { .. } => FailureCode::AuditGapUnfillable,
        }
    }
}
