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
use crate::v4::wire::outbound::OutboundFrame;

/// Errors returned by handlers. Each is answered with the frame it makes
/// of itself: a refusal (`nack`, `stream_nack`), or `channel_error` when
/// the session cannot continue (`is_session_fatal`).
#[derive(Debug)]
pub enum HandlerError {
    FrameDisallowedInState,
    ClearanceInsufficient,
    StreamAlreadyOpen(u8),
    /// As many inbound transfers as the session takes are open, or ended
    /// with the application yet to take their ends.
    StreamIdExhausted,
    PendingRequestsExhausted,
    /// The peer sent more chunks than the session's `limit`, the credit it
    /// was granted (`stream::flow_control`).
    FlowControlViolated { limit: u64 },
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
    /// The peer answered a delivery this end never sent: the two ends no
    /// longer count deliveries alike, so no later answer can be trusted
    /// to name the message it is about.
    DeliveryUnknown(channel::deliveries::NeverSent),
    /// A stream frame arrived without its stream header.
    MissingStreamHeader,
    /// A shared-memory arena the frame names is not set up.
    ArenaUnknown { arena_id: u8 },
    /// A SharedMemRef does not match its arena's slot state (generation,
    /// bounds or digest).
    SharedMemRefInvalid { arena_id: u8, slot: u16 },
    /// A DmaBufRef's descriptors are not the next on the sidechannel.
    DescriptorMissing { payload_id: u8 },
}

impl From<crate::v4::codec::CodecError> for HandlerError {
    fn from(error: crate::v4::codec::CodecError) -> Self {
        Self::Codec(error)
    }
}

impl From<channel::deliveries::NeverSent> for HandlerError {
    fn from(unsent: channel::deliveries::NeverSent) -> Self {
        Self::DeliveryUnknown(unsent)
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
            Self::DeliveryUnknown(unsent) => {
                write!(f, "delivery {} answered, and {} is the last sent", unsent.number, unsent.last)
            }
            Self::MissingStreamHeader => f.write_str("stream frame without its header"),
            Self::ArenaUnknown { arena_id } => write!(f, "no arena {arena_id}"),
            Self::SharedMemRefInvalid { arena_id, slot } => {
                write!(f, "shared memory ref to arena {arena_id} slot {slot} does not validate")
            }
            Self::DescriptorMissing { payload_id } => write!(f, "the descriptors of DMA-BUF {payload_id} were not sent before it"),
            Self::FlowControlViolated { limit } => write!(f, "more chunks sent than the {limit} the session was granted"),
            Self::StreamAlreadyOpen(stream) => write!(f, "stream {stream} already open"),
            other => write!(f, "{:?}", other.failure_code()),
        }
    }
}

impl std::error::Error for HandlerError {}

impl HandlerError {
    /// Whether the session cannot continue after this error: a frame's
    /// effect that keeps the audit chain or the keys consistent was lost,
    /// or the peer sent what it was given no credit for.
    #[must_use]
    pub fn is_session_fatal(&self) -> bool {
        matches!(
            self,
            Self::Rotation(_)
                | Self::KeyDerivation(_)
                | Self::QueueFull { .. }
                | Self::FlowControlViolated { .. }
                | Self::DeliveryUnknown(_)
        )
    }

    /// The CHANNEL_ERROR that tells the peer its session ends for this
    /// error, raised by the frame `cause` names.
    #[must_use]
    pub fn channel_error(&self, cause: crate::v4::codec::channel::error::Cause) -> OutboundFrame {
        OutboundFrame::channel_error(self.failure_code(), Some(cause), &self.to_string())
    }

    /// The STREAM_NACK that refuses, for this error, the transfer
    /// `transfer_id` on `stream_id` (`None` when the frame refused named
    /// none) at chunk `chunk_index`.
    #[must_use]
    pub fn stream_nack(&self, stream_id: u8, transfer_id: Option<uuid::Uuid>, chunk_index: u32) -> OutboundFrame {
        OutboundFrame::stream_nack(stream_id, transfer_id, chunk_index, self.failure_code(), &self.to_string())
    }

    /// The CHANNEL_NACK that refuses, for this error, the frame `refused`
    /// names; `delivery` is its number when it was a delivery
    /// (`channel::deliveries`).
    #[must_use]
    pub fn nack(&self, delivery: Option<std::num::NonZeroU64>, refused: crate::v4::codec::channel::error::Cause) -> OutboundFrame {
        OutboundFrame::nack(delivery, refused, self.failure_code(), &self.to_string())
    }

    /// Map to the wire-level failure code for CHANNEL_NACK / CHANNEL_ERROR.
    pub fn failure_code(&self) -> FailureCode {
        match self {
            Self::FrameDisallowedInState => FailureCode::FrameDisallowedInState,
            Self::ClearanceInsufficient => FailureCode::ClearanceInsufficient,
            Self::StreamAlreadyOpen(_) => FailureCode::StreamAlreadyOpen,
            Self::StreamIdExhausted => FailureCode::StreamIdExhausted,
            Self::PendingRequestsExhausted => FailureCode::PendingRequestsExhausted,
            Self::FlowControlViolated { .. } => FailureCode::BudgetExhausted,
            Self::Codec(_) | Self::MissingStreamHeader => FailureCode::FrameMalformed,
            Self::Rotation(_) | Self::KeyDerivation(_) => FailureCode::KeyRotationAborted,
            Self::QueueFull { .. } => FailureCode::BackpressureExhausted,
            Self::ClassUnknown(_) => FailureCode::FrameClassUnknown,
            Self::KindUnknown { .. } => FailureCode::FrameKindUnknown,
            Self::LaneMismatch { .. } => FailureCode::FrameClassLaneMismatch,
            Self::Refused(code) => *code,
            Self::DeliveryUnknown(_) => FailureCode::DeliveryUnknown,
            Self::ArenaUnknown { .. } | Self::SharedMemRefInvalid { .. } | Self::DescriptorMissing { .. } => {
                FailureCode::FrameDisallowedInState
            }
        }
    }
}
