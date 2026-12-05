//! Client-side types — errors, success structs, inbound frame types.
//!
//! All operations return `Result<SuccessType, ErrorType>`. No flat enums
//! mixing success and failure. Callers use `?` for the common path and
//! match on the error for specific failure handling.

use std::time::Duration;

use bytes::Bytes;
use tokio::sync::oneshot;

use crate::v4::codec::CodecError;
use crate::v4::io::lane_channels::PlaintextBuf;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::SendFrameError;

// ── Client lifecycle errors ──────────────────────────────────────

/// Errors from client connect/handshake operations.
#[derive(Debug)]
pub enum ClientError {
    Connect(std::io::Error),
    Handshake(crate::v4::session::handshake::HandshakeError),
    /// The connection's lanes have ended: nothing more can be sent on it.
    ConnectionClosed,
    /// The listener runs as a user the dialler's `HandshakeConfig::listener_uid`
    /// does not accept; nothing was sent to it.
    ListenerUidDisallowed { uid: u32 },
    /// The payload does not fit its frame; nothing was sent.
    Encode(CodecError),
    /// The frame is larger than its lane carries, or the session's
    /// outbound queue had no room for a send that could not wait; nothing
    /// was sent and the session is unaffected.
    NotQueued(SendFrameError),
    /// The listener's offer of a sidechannel, which follows a handshake
    /// that negotiated shared-memory streaming, did not arrive whole.
    #[cfg(target_os = "linux")]
    Sidechannel(crate::v4::streaming::sidechannel::SideChannelError),
}

impl From<CodecError> for ClientError {
    fn from(error: CodecError) -> Self {
        Self::Encode(error)
    }
}

impl From<SendFrameError> for ClientError {
    fn from(error: SendFrameError) -> Self {
        match error {
            SendFrameError::TooLarge { .. } | SendFrameError::Full => Self::NotQueued(error),
            SendFrameError::Closed => Self::ConnectionClosed,
        }
    }
}

impl From<SendFrameError> for SendError {
    fn from(error: SendFrameError) -> Self {
        match error {
            SendFrameError::TooLarge { .. } | SendFrameError::Full => Self::NotQueued(error),
            SendFrameError::Closed => Self::ConnectionNotActive,
        }
    }
}

impl From<SendFrameError> for RequestReplyError {
    fn from(error: SendFrameError) -> Self {
        match error {
            SendFrameError::TooLarge { .. } | SendFrameError::Full => Self::NotQueued(error),
            SendFrameError::Closed => Self::ChannelClosed,
        }
    }
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(e) => write!(f, "connect failed: {e}"),
            Self::Handshake(e) => write!(f, "handshake failed: {e}"),
            Self::ConnectionClosed => write!(f, "connection closed"),
            Self::ListenerUidDisallowed { uid } => {
                write!(f, "listener runs as uid {uid}, which is not accepted")
            }
            Self::Encode(e) => write!(f, "payload does not fit its frame: {e}"),
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
            #[cfg(target_os = "linux")]
            Self::Sidechannel(e) => write!(f, "sidechannel offer not received: {e}"),
        }
    }
}

impl std::error::Error for ClientError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Connect(e) => Some(e),
            Self::Handshake(e) => Some(e),
            Self::Encode(e) => Some(e),
            Self::NotQueued(e) => Some(e),
            #[cfg(target_os = "linux")]
            Self::Sidechannel(e) => Some(e),
            Self::ConnectionClosed | Self::ListenerUidDisallowed { .. } => None,
        }
    }
}

// ── Send operation types ─────────────────────────────────────────

/// Successful delivery of a control-plane frame.
#[derive(Debug)]
pub struct SendDelivered;

/// Errors from a control-plane send operation.
#[derive(Debug)]
pub enum SendError {
    AckTimeout,
    WriteFailed(String),
    ConnectionNotActive,
    /// The peer refused the message, with its reason.
    Rejected { reason_code: FailureCode, detail: String },
    /// The payload does not fit its frame; nothing was sent.
    Encode(CodecError),
    /// The frame is larger than its lane carries; nothing was sent and the
    /// session is unaffected.
    NotQueued(SendFrameError),
}

impl From<CodecError> for SendError {
    fn from(error: CodecError) -> Self {
        Self::Encode(error)
    }
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AckTimeout => write!(f, "ack timeout"),
            Self::WriteFailed(s) => write!(f, "write failed: {s}"),
            Self::ConnectionNotActive => write!(f, "connection not active"),
            Self::Rejected { reason_code, detail } =>
                write!(f, "peer rejected request ({reason_code:?}): {detail}"),
            Self::Encode(e) => write!(f, "payload does not fit its frame: {e}"),
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
        }
    }
}

impl std::error::Error for SendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Encode(e) => Some(e),
            Self::NotQueued(e) => Some(e),
            _ => None,
        }
    }
}

// ── Key rotation ────────────────────────────────────────────────

/// Why [`IpcClient::rotate_keys`](super::IpcClient::rotate_keys) did not
/// complete.
#[derive(Debug)]
pub enum RotateError {
    /// The connection is not in an active phase; nothing was asked of it.
    ConnectionNotActive,
    /// The connection ended before the rotation did.
    ConnectionLost,
    /// The rotation did not start, or the peer did not complete it.
    Refused(crate::v4::session::rotation::RotationError),
}

impl std::fmt::Display for RotateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ConnectionNotActive => "connection not active",
            Self::ConnectionLost => "connection lost during key rotation",
            Self::Refused(_) => "key rotation refused",
        })
    }
}

impl std::error::Error for RotateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(error) => Some(error),
            Self::ConnectionNotActive | Self::ConnectionLost => None,
        }
    }
}

// ── Request-reply types ─────────────────────────────────────────

/// The decoded reply payload from a `request_reply()` call.
///
/// Contains the application-level payload bytes (already decoded from
/// wire format by the transport) and the transport-level status_phase.
/// The caller deserializes `payload` with their own codec (e.g., postcard
/// for `DaemonResponse`).
#[derive(Debug)]
pub struct ReplyPayload {
    /// The application payload from the reply: a view of the reply
    /// frame's decrypted buffer.
    pub payload: Bytes,
    /// Transport-level status phase from the reply frame.
    pub status_phase: u32,
}

/// Errors from a `request_reply()` operation.
#[derive(Debug)]
pub enum RequestReplyError {
    /// The reply was not received within the timeout.
    Timeout,
    /// The connection is not in an active phase.
    ConnectionNotActive,
    /// The request was rejected by the peer, with its reason.
    Rejected { reason_code: FailureCode, detail: String },
    /// The reply channel was dropped (connection lost).
    ChannelClosed,
    /// The payload does not fit its frame; nothing was sent.
    Encode(CodecError),
    /// The frame is larger than its lane carries; nothing was sent and the
    /// session is unaffected.
    NotQueued(SendFrameError),
}

impl From<CodecError> for RequestReplyError {
    fn from(error: CodecError) -> Self {
        Self::Encode(error)
    }
}

impl std::fmt::Display for RequestReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => write!(f, "request-reply timeout"),
            Self::ConnectionNotActive => write!(f, "connection not active"),
            Self::Rejected { reason_code, detail } =>
                write!(f, "peer rejected request ({reason_code:?}): {detail}"),
            Self::ChannelClosed => write!(f, "reply channel closed"),
            Self::Encode(e) => write!(f, "payload does not fit its frame: {e}"),
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
        }
    }
}

impl std::error::Error for RequestReplyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Encode(e) => Some(e),
            Self::NotQueued(e) => Some(e),
            _ => None,
        }
    }
}

/// Oneshot sender type for per-request reply delivery.
///
/// Used by `ClientRouter::on_reply` and `SendState::request_reply`.
/// Defined once here to avoid repeating the full generic signature
/// at every construction and storage site.
pub type ReplySender = oneshot::Sender<Result<ReplyPayload, RequestReplyError>>;

// ── Bulk transfer types ──────────────────────────────────────────

/// Successful delivery of a bulk data transfer.
#[derive(Debug)]
pub struct BulkDelivered {
    pub bytes_transferred: u64,
    pub duration: Duration,
    pub chunks: u64,
}

/// Errors from a bulk data transfer.
#[derive(Debug)]
pub enum BulkError {
    AckTimeout { bytes_sent: u64, chunks_sent: u64 },
    WriteFailed { bytes_sent: u64, chunks_sent: u64, detail: String },
    IntegrityFailed,
    ConnectionLost,
    PeerRejected { reason: String },
    Cancelled,
    StreamBusy,
    /// The payload has more chunks than a u32 chunk index names.
    PayloadTooLarge { bytes: usize },
    /// An inbound transfer ended without completing.
    TransferFailed { stream_id: u8, reason: &'static str },
}

impl std::fmt::Display for BulkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AckTimeout { bytes_sent, chunks_sent } =>
                write!(f, "bulk ack timeout: {bytes_sent} bytes, {chunks_sent} chunks sent"),
            Self::WriteFailed { detail, .. } => write!(f, "bulk write failed: {detail}"),
            Self::IntegrityFailed => write!(f, "content hash verification failed"),
            Self::ConnectionLost => write!(f, "connection lost during transfer"),
            Self::PeerRejected { reason } => write!(f, "peer rejected transfer: {reason}"),
            Self::Cancelled => write!(f, "transfer cancelled"),
            Self::StreamBusy => write!(f, "stream_id already in use"),
            Self::PayloadTooLarge { bytes } => write!(f, "a {bytes}-byte payload has more chunks than a chunk index names"),
            Self::TransferFailed { stream_id, reason } => write!(f, "inbound transfer on stream {stream_id} failed: {reason}"),
        }
    }
}

impl std::error::Error for BulkError {}

// ── Inbound frame types ──────────────────────────────────────────

/// What the peer sent for the client's application to handle
/// ([`IpcClient::recv`](super::IpcClient::recv)). The session and peer it
/// came from are the client's own (`session_id`, `peer_id`). A datagram's
/// payload is a view of its frame's decrypted buffer, not a copy.
#[derive(Debug)]
pub enum Inbound {
    /// A request, to be answered with a DATAGRAM_REPLY naming `message_id`.
    Request { message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes },
    /// A notification; no reply is expected.
    Notify { message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes },
    /// An event published on a topic.
    Publish { subscription_id: uuid::Uuid, topic_hash: [u8; 32], event_seq: u32, payload: Bytes },
    /// A reply `request_reply` did not take: the answer to a
    /// `send_request` (which awaits only the acknowledgement), or one
    /// nothing was waiting for.
    Reply { message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes },
    /// A rejection of a message no pending call was waiting on.
    Reject { rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: String },
    /// A shared-arena slot's contents, copied out: delivered here when no
    /// arena write handler is set.
    ArenaWrite { shmref: crate::v4::streaming::shared_arena::SharedMemRef, data: Vec<u8> },
    /// A DMA-BUF: its description, its descriptor, and its fence's when the
    /// sender attached one.
    DmaBuf {
        dmabuf: crate::v4::streaming::dmabuf::DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    },
}

// ── Bulk chunk — zero-copy streaming delivery ────────────────────

/// One step of an inbound transfer (streaming API): a chunk, in index
/// order per stream, or the transfer's one end.
///
/// The application calls `chunk.payload()` to get `&[u8]`. The end is
/// [`BulkChunk::is_last`]: [`BulkChunk::failure`] tells a failed transfer
/// (its chunks so far are not the transfer) from a completed one (content
/// hash and byte count verified); an end's `payload()` is `&[]`.
pub struct BulkChunk {
    pub stream_id: u8,
    /// The chunk index; for a completed end, the transfer's chunk count.
    pub chunk_seq: u32,
    data: ChunkData,
}

enum ChunkData {
    Payload(PlaintextBuf),
    Complete,
    Failed(&'static str),
}

impl BulkChunk {
    /// Whether this is the transfer's end, completed or failed.
    #[must_use]
    pub fn is_last(&self) -> bool {
        !matches!(self.data, ChunkData::Payload(_))
    }

    /// Why the transfer failed, when this is a failed end.
    #[must_use]
    pub fn failure(&self) -> Option<&'static str> {
        match self.data {
            ChunkData::Failed(reason) => Some(reason),
            ChunkData::Payload(_) | ChunkData::Complete => None,
        }
    }

    /// The decrypted plaintext payload; `&[]` for an end.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        match &self.data {
            ChunkData::Payload(buf) => buf,
            ChunkData::Complete | ChunkData::Failed(_) => &[],
        }
    }

    /// Consume the chunk and take ownership of the plaintext buffer; `None`
    /// for an end. When the returned PlaintextBuf drops, pooled buffers
    /// return to the recv freelist.
    #[must_use]
    pub fn into_plaintext(self) -> Option<PlaintextBuf> {
        match self.data {
            ChunkData::Payload(buf) => Some(buf),
            ChunkData::Complete | ChunkData::Failed(_) => None,
        }
    }

    /// The step a Data lane signal delivers (transport-internal).
    pub(crate) fn from_signal(signal: crate::v4::io::control_loop::BulkDataSignal) -> Self {
        use crate::v4::io::control_loop::BulkDataSignal;
        match signal {
            BulkDataSignal::Chunk { stream_id, chunk_index, data } => {
                Self { stream_id, chunk_seq: chunk_index, data: ChunkData::Payload(data) }
            }
            BulkDataSignal::Complete { stream_id, total_chunks, .. } => {
                Self { stream_id, chunk_seq: total_chunks, data: ChunkData::Complete }
            }
            BulkDataSignal::Failed { stream_id, reason, .. } => {
                Self { stream_id, chunk_seq: 0, data: ChunkData::Failed(reason) }
            }
        }
    }
}

impl std::fmt::Debug for BulkChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkChunk")
            .field("stream_id", &self.stream_id)
            .field("chunk_seq", &self.chunk_seq)
            .field("payload_len", &self.payload().len())
            .field("is_last", &self.is_last())
            .field("failure", &self.failure())
            .finish()
    }
}

// ── Connection lifecycle ─────────────────────────────────────────

/// Connection lifecycle phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClientPhase {
    Ready,
    Active,
    Degraded,
    Dead,
    Closed,
}

impl ClientPhase {
    pub fn can_send(self) -> bool {
        matches!(self, Self::Ready | Self::Active | Self::Degraded)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Dead | Self::Closed)
    }
}
