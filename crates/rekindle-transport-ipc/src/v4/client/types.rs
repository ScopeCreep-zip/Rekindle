//! Client-side types — errors, success structs, inbound frame types.
//!
//! All operations return `Result<SuccessType, ErrorType>`. No flat enums
//! mixing success and failure. Callers use `?` for the common path and
//! match on the error for specific failure handling.

use std::time::Duration;

use bytes::Bytes;
use tokio::sync::oneshot;

use crate::v4::stream::flow_control::HeldBuf;
use crate::v4::streaming::SharedMemRef;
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
    /// The message is larger than any message is
    /// (`wire::constants::MAX_MESSAGE_LEN`), or the frame than its lane
    /// carries; or there was no room: in the session's outbound queue,
    /// for a send that could not wait, or at the peer, for the body of a
    /// message sent ahead of it. Nothing of the message reached the
    /// peer's application and the session is unaffected.
    NotQueued(SendFrameError),
    /// The message was to be sent at `level`, above the clearance the
    /// session agreed (`session`): nothing was sent.
    AboveClearance { level: Clearance, session: Clearance },
    /// The listener's offer of a sidechannel, which follows a handshake
    /// that negotiated shared-memory streaming, did not arrive whole.
    #[cfg(target_os = "linux")]
    Sidechannel(crate::v4::streaming::sidechannel::SideChannelError),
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
            SendFrameError::Closed => Self::SessionEnded(None),
        }
    }
}

impl From<SendFrameError> for RequestReplyError {
    fn from(error: SendFrameError) -> Self {
        match error {
            SendFrameError::TooLarge { .. } | SendFrameError::Full => Self::NotQueued(error),
            SendFrameError::Closed => Self::SessionEnded(None),
        }
    }
}

/// How the session a call was made on ended, as the call was told it:
/// `None` when the call met the session's end before its lanes had said
/// how (a call made as the session was ending); `IpcClient::closed` waits
/// for it.
pub type Ended = Option<crate::v4::io::read_task::SessionOutcome>;

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(e) => write!(f, "connect failed: {e}"),
            Self::Handshake(e) => write!(f, "handshake failed: {e}"),
            Self::ConnectionClosed => write!(f, "connection closed"),
            Self::ListenerUidDisallowed { uid } => {
                write!(f, "listener runs as uid {uid}, which is not accepted")
            }
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
            Self::AboveClearance { level, session } => above_clearance(f, *level, *session),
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
            Self::NotQueued(e) => Some(e),
            #[cfg(target_os = "linux")]
            Self::Sidechannel(e) => Some(e),
            Self::ConnectionClosed | Self::ListenerUidDisallowed { .. } | Self::AboveClearance { .. } => None,
        }
    }
}

/// What every error says of a message not sent for its level.
fn above_clearance(f: &mut std::fmt::Formatter<'_>, level: Clearance, session: Clearance) -> std::fmt::Result {
    write!(f, "not sent at {level:?}: the session's clearance is {session:?}")
}

// ── Send operation types ─────────────────────────────────────────

/// Successful delivery of a control-plane frame.
#[derive(Debug)]
pub struct SendDelivered;

/// Errors from a control-plane send operation.
#[derive(Debug)]
pub enum SendError {
    AckTimeout,
    /// The session ended, before the call or while it waited: no
    /// acknowledgement is coming.
    SessionEnded(Ended),
    /// The peer refused the message, with its reason.
    Rejected { reason_code: FailureCode, detail: String },
    /// The frame is larger than its lane carries; nothing was sent and the
    /// session is unaffected.
    NotQueued(SendFrameError),
    /// The request was to be sent at `level`, above the clearance the
    /// session agreed (`session`): nothing was sent.
    AboveClearance { level: Clearance, session: Clearance },
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AboveClearance { level, session } => above_clearance(f, *level, *session),
            Self::AckTimeout => write!(f, "ack timeout"),
            Self::SessionEnded(Some(outcome)) => write!(f, "session ended: {outcome:?}"),
            Self::SessionEnded(None) => write!(f, "session ended"),
            Self::Rejected { reason_code, detail } =>
                write!(f, "peer rejected request ({reason_code:?}): {detail}"),
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
        }
    }
}

impl std::error::Error for SendError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotQueued(e) => Some(e),
            Self::AckTimeout | Self::SessionEnded(_) | Self::Rejected { .. } | Self::AboveClearance { .. } => None,
        }
    }
}

// ── Key rotation ────────────────────────────────────────────────

/// Why [`IpcClient::rotate_keys`](super::IpcClient::rotate_keys) did not
/// complete.
#[derive(Debug)]
pub enum RotateError {
    /// The session ended, before the call or before the rotation did.
    SessionEnded(Ended),
    /// The rotation did not start, or the peer did not complete it.
    Refused(crate::v4::session::rotation::RotationError),
}

impl std::fmt::Display for RotateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SessionEnded(Some(outcome)) => write!(f, "session ended during key rotation: {outcome:?}"),
            Self::SessionEnded(None) => write!(f, "session ended during key rotation"),
            Self::Refused(_) => write!(f, "key rotation refused"),
        }
    }
}

impl std::error::Error for RotateError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Refused(error) => Some(error),
            Self::SessionEnded(_) => None,
        }
    }
}

// ── Request-reply types ─────────────────────────────────────────

/// The peer's answer to a `request_reply()` call: its application's
/// payload and status, both the application's own, which the transport
/// carries and gives no meaning.
#[derive(Debug)]
pub struct ReplyPayload {
    /// The application payload from the reply: a view of the reply
    /// frame's decrypted buffer.
    pub payload: Bytes,
    /// The answering application's status of its answer.
    pub status_phase: u32,
}

/// Errors from a `request_reply()` operation.
#[derive(Debug)]
pub enum RequestReplyError {
    /// The reply was not received within the timeout.
    Timeout,
    /// The request was rejected by the peer, with its reason.
    Rejected { reason_code: FailureCode, detail: String },
    /// The session ended, before the call or while it waited: no answer
    /// is coming.
    SessionEnded(Ended),
    /// The frame is larger than its lane carries; nothing was sent and the
    /// session is unaffected.
    NotQueued(SendFrameError),
    /// The request was to be sent at `level`, above the clearance the
    /// session agreed (`session`): nothing was sent.
    AboveClearance { level: Clearance, session: Clearance },
}

impl std::fmt::Display for RequestReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AboveClearance { level, session } => above_clearance(f, *level, *session),
            Self::Timeout => write!(f, "request-reply timeout"),
            Self::Rejected { reason_code, detail } =>
                write!(f, "peer rejected request ({reason_code:?}): {detail}"),
            Self::SessionEnded(Some(outcome)) => write!(f, "session ended: {outcome:?}"),
            Self::SessionEnded(None) => write!(f, "session ended"),
            Self::NotQueued(e) => write!(f, "frame not sent: {e}"),
        }
    }
}

impl std::error::Error for RequestReplyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NotQueued(e) => Some(e),
            Self::Timeout | Self::Rejected { .. } | Self::SessionEnded(_) | Self::AboveClearance { .. } => None,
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

/// How long a transfer is given: its dispatch, which goes no faster than
/// the receiver's application reads, and the wait for its acknowledgement.
/// A `Duration` converts to [`TransferDeadline::Within`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDeadline {
    /// This long, whatever the transfer's size: the caller's own bound.
    Within(Duration),
    /// What the session gives a transfer of its size
    /// (`config::Deadlines::transfer`): longer for a larger one.
    ForItsSize,
}

impl From<Duration> for TransferDeadline {
    fn from(within: Duration) -> Self {
        Self::Within(within)
    }
}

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
    /// Every chunk was dispatched and the receiver's acknowledgement did
    /// not come within the deadline. The transfer is cancelled.
    AckTimeout { bytes_sent: u64, chunks_sent: u64 },
    /// The transfer was not dispatched whole within the deadline: its
    /// receiver granted no credit for the rest (its application is not
    /// reading), or this end had no buffer to send from. The transfer is
    /// cancelled.
    DispatchTimeout,
    WriteFailed { bytes_sent: u64, chunks_sent: u64, detail: String },
    /// The session ended, before the transfer or under it: no answer to
    /// it is coming on this session.
    SessionEnded(Ended),
    /// The receiver refused the transfer (STREAM_NACK): why, as its code
    /// (`ContentHashMismatch` when the content did not prove the stated
    /// hash, `ReceiverAbandoned` when its application gave the transfer
    /// up), the chunk it names, and its text for whoever reads it.
    PeerRejected { reason_code: FailureCode, chunk_index: u32, detail: String },
    /// The receiver does not continue the transfer (STREAM_RESUME_DENY),
    /// for this reason: it keeps nothing of it (`TransferIdUnknown`),
    /// kept it for less long than the resume took
    /// (`ResumeWindowExpired`), holds it under another announcement
    /// (`ContentAnchorMismatch`), or its application no longer has what
    /// it was given (the application's own code). Nothing was sent; the
    /// transfer is sent anew with `send_bulk`.
    ResumeRefused { reason_code: FailureCode },
    Cancelled,
    StreamBusy,
    /// The stream carries message bodies
    /// (`wire::constants::FIRST_BODY_STREAM` and up): the session's own,
    /// on which no application's transfer is sent. Nothing was sent.
    StreamReserved { stream_id: u8 },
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
            Self::DispatchTimeout => write!(f, "transfer not dispatched within its deadline"),
            Self::WriteFailed { detail, .. } => write!(f, "bulk write failed: {detail}"),
            Self::SessionEnded(Some(outcome)) => write!(f, "session ended during transfer: {outcome:?}"),
            Self::SessionEnded(None) => write!(f, "session ended during transfer"),
            Self::PeerRejected { reason_code, chunk_index, detail } => {
                write!(f, "peer rejected transfer ({reason_code:?}) at chunk {chunk_index}: {detail}")
            }
            Self::ResumeRefused { reason_code } => write!(f, "peer does not continue the transfer ({reason_code:?})"),
            Self::Cancelled => write!(f, "transfer cancelled"),
            Self::StreamBusy => write!(f, "stream_id already in use"),
            Self::StreamReserved { stream_id } => write!(f, "stream {stream_id} carries message bodies and no transfer of an application's"),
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
/// payload is a view of its frame's decrypted buffer, not a copy. An event
/// on a topic is not among them: it comes through the subscription that
/// asked for it ([`Subscription::recv`](super::Subscription::recv)).
#[derive(Debug)]
pub enum Inbound {
    /// A request the peer waits on an answer to, with the one way to
    /// answer it (`Request::answer`): replied to or rejected through it,
    /// from any task; let go of, the peer is told the request went
    /// unanswered.
    Request(crate::v4::router::Request),
    /// A notification; no reply is expected.
    Notify { message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes },
    /// The peer refused a message of this end's that no call awaited an
    /// answer to: a notification (`send_notify`). An answer to a request,
    /// reply or rejection, is its call's (`request_reply`) and is never
    /// here: one whose caller stopped waiting, or awaited only that the
    /// request was taken (`send_request`), reaches nobody.
    Reject { rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: String },
    /// The peer withdrew content it offered or sent before: a later
    /// reference to it is not to be taken on the strength of what was
    /// held for this peer (`IpcClient::set_content_holder`).
    ContentRevoked { content_hash: [u8; 32] },
    /// The peer's answer to this end stopping its transfer `transfer_id`
    /// on `stream_id` (`cancel_bulk`, or a send given up at its
    /// deadline): what the peer holds of it and for how long it keeps it,
    /// which is what `resume_bulk` continues from. Nothing kept
    /// (`Held::kept_for_ms` zero) means the transfer is sent anew.
    TransferHeld { stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held },
    /// A shared-arena slot's contents, copied out: delivered here when no
    /// arena write handler is set.
    ArenaWrite { shmref: SharedMemRef, data: Vec<u8> },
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
/// order per transfer; a suspension; or the transfer's one end.
///
/// The application calls `chunk.payload()` to get `&[u8]`. The end is
/// [`BulkChunk::is_last`]: [`BulkChunk::failure`] tells a failed transfer
/// (its chunks so far are not the transfer) from a completed one (content
/// hash and byte count verified); an end's `payload()` is `&[]`.
///
/// A step that is [`BulkChunk::suspended`] says the transfer was
/// interrupted and is kept for its sender to continue: it is not an end.
/// An application that wants the transfer keeps the chunks it took, under
/// the transfer's id; the transfer's next chunk, when its sender
/// continues it, is the one after the last given, on whichever stream it
/// is continued. Its end comes once, later: completed, or failed when
/// nobody continues it in time. An application that will not keep what
/// it took says so (`IpcClient::forget_suspended`).
///
/// A chunk is held against the sender's credit for as long as the
/// application keeps it, or the buffer taken from it
/// ([`BulkChunk::into_plaintext`]): the sender is granted more of the
/// transfer, and of the session, as chunks are dropped. An application
/// that keeps every chunk of a transfer larger than its window never
/// receives the rest.
pub struct BulkChunk {
    pub stream_id: u8,
    /// The transfer the step is of: what an application keeps a
    /// transfer's chunks under, since a stream number is reused and a
    /// transfer continued after a suspension may go on on another.
    pub transfer_id: uuid::Uuid,
    /// The chunk index; for a completed end, the transfer's chunk count;
    /// for a suspension, how many chunks were given.
    pub chunk_seq: u32,
    data: ChunkData,
}

enum ChunkData {
    Payload { buf: HeldBuf, announced_bytes: u64 },
    Suspended(crate::v4::stream::resume::Held),
    Complete,
    Failed(&'static str),
}

impl BulkChunk {
    /// Whether this is the transfer's end, completed or failed.
    #[must_use]
    pub fn is_last(&self) -> bool {
        matches!(self.data, ChunkData::Complete | ChunkData::Failed(_))
    }

    /// Why the transfer failed, when this is a failed end.
    #[must_use]
    pub fn failure(&self) -> Option<&'static str> {
        match self.data {
            ChunkData::Failed(reason) => Some(reason),
            ChunkData::Payload { .. } | ChunkData::Suspended(_) | ChunkData::Complete => None,
        }
    }

    /// What was given of the transfer and for how long it is kept for its
    /// sender to continue, when this step says the transfer was
    /// suspended.
    #[must_use]
    pub fn suspended(&self) -> Option<crate::v4::stream::resume::Held> {
        match self.data {
            ChunkData::Suspended(held) => Some(held),
            ChunkData::Payload { .. } | ChunkData::Complete | ChunkData::Failed(_) => None,
        }
    }

    /// The bytes the chunk's whole transfer was announced as (its
    /// STREAM_OPEN's statement, which every chunk of it is held to), for
    /// an application that makes room for the transfer once; `None` for
    /// a step that is not a chunk.
    #[must_use]
    pub fn announced_bytes(&self) -> Option<u64> {
        match self.data {
            ChunkData::Payload { announced_bytes, .. } => Some(announced_bytes),
            ChunkData::Suspended(_) | ChunkData::Complete | ChunkData::Failed(_) => None,
        }
    }

    /// The decrypted plaintext payload; `&[]` for a step that is not a
    /// chunk.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        match &self.data {
            ChunkData::Payload { buf, .. } => buf,
            ChunkData::Suspended(_) | ChunkData::Complete | ChunkData::Failed(_) => &[],
        }
    }

    /// Consume the chunk and take ownership of the plaintext buffer; `None`
    /// for a step that is not a chunk. When the returned buffer drops, a
    /// pooled buffer returns to the receive pool and the chunk is released
    /// to its sender's credit.
    #[must_use]
    pub fn into_plaintext(self) -> Option<HeldBuf> {
        match self.data {
            ChunkData::Payload { buf, .. } => Some(buf),
            ChunkData::Suspended(_) | ChunkData::Complete | ChunkData::Failed(_) => None,
        }
    }

    /// The step a Data lane signal delivers (transport-internal). An end
    /// is taken by the application here: what the signal held of the
    /// session's room for transfers is let go.
    pub(crate) fn from_signal(signal: crate::v4::io::control_loop::BulkDataSignal) -> Self {
        use crate::v4::io::control_loop::BulkDataSignal;
        match signal {
            BulkDataSignal::Chunk { stream_id, transfer_id, chunk_index, announced_bytes, data } => {
                Self { stream_id, transfer_id, chunk_seq: chunk_index, data: ChunkData::Payload { buf: data, announced_bytes } }
            }
            BulkDataSignal::Suspended { stream_id, transfer_id, held } => {
                Self { stream_id, transfer_id, chunk_seq: held.chunks, data: ChunkData::Suspended(held) }
            }
            BulkDataSignal::Complete { stream_id, transfer_id, total_chunks, .. } => {
                Self { stream_id, transfer_id, chunk_seq: total_chunks, data: ChunkData::Complete }
            }
            BulkDataSignal::Failed { stream_id, transfer_id, reason, .. } => {
                Self { stream_id, transfer_id, chunk_seq: 0, data: ChunkData::Failed(reason) }
            }
        }
    }
}

impl std::fmt::Debug for BulkChunk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkChunk")
            .field("stream_id", &self.stream_id)
            .field("transfer_id", &self.transfer_id)
            .field("chunk_seq", &self.chunk_seq)
            .field("payload_len", &self.payload().len())
            .field("is_last", &self.is_last())
            .field("failure", &self.failure())
            .field("suspended", &self.suspended())
            .finish_non_exhaustive()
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
