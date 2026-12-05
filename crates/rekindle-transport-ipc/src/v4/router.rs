//! FrameRouter — the single injection point between transport and application.
//!
//! The transport decodes, authenticates, and routes every frame. Application-visible
//! content is delivered through this trait. Implementations MUST be Send + Sync
//! and non-blocking — a blocking callback starves the connection's read loop.

use std::fmt;
use std::sync::Arc;

use bytes::Bytes;

use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;

/// Metadata about the connection that produced a callback.
/// Passed to every FrameRouter method so the application can make
/// routing decisions without maintaining its own conn_id mapping.
#[derive(Debug, Clone)]
pub struct ConnectionInfo {
    pub conn_id: u64,
    pub session_id: uuid::Uuid,
    /// The peer's id: BLAKE3 of the static key Noise authenticated for it.
    pub peer_id: [u8; 32],
    /// The name the listener's admission policy admitted the peer under
    /// (`session::admission`); `None` on a dialler and for an unnamed peer.
    pub principal: Option<Arc<str>>,
    /// The peer process's kernel credentials, latched at connect
    /// (`socket::PeerCredentials`; the pid is `None` where the platform
    /// does not report it): for authorizing each request by its caller.
    pub peer_credentials: crate::v4::socket::PeerCredentials,
    pub clearance: Clearance,
    pub capabilities: CapabilityBits,
}

/// Application-visible connection lifecycle phase.
///
/// The transport fires `on_connection_state_change` with these variants.
/// The application matches exhaustively — no stringly-typed contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectionPhase {
    Handshaking,
    Established,
    Degraded,
    Draining,
    Dead,
    Closed,
}

impl fmt::Display for ConnectionPhase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Handshaking => write!(f, "Handshaking"),
            Self::Established => write!(f, "Established"),
            Self::Degraded => write!(f, "Degraded"),
            Self::Draining => write!(f, "Draining"),
            Self::Dead => write!(f, "Dead"),
            Self::Closed => write!(f, "Closed"),
        }
    }
}

/// The application did not take a delivery: the peer is told with this
/// failure code (a NACK naming the message) in place of an acknowledgement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub FailureCode);

/// Whether the application took a delivery.
pub type Delivery = Result<(), Refused>;

/// Application-level frame routing. The transport calls these methods
/// after full authentication (EMAC, HeaderMAC, AEAD) and protocol-level
/// processing (audit chain, flow control, conditions evaluation).
///
/// Every frame an application handles has its own typed callback. A
/// delivery the peer waits on an acknowledgement for (request, notify,
/// publish) returns a [`Delivery`]: the transport acknowledges it only
/// when the application took it.
///
/// A datagram's payload is a [`Bytes`]: a view of the frame's decrypted
/// buffer, not a copy. An application that keeps it holds the buffer; one
/// that only reads it drops the view on return.
pub trait FrameRouter: Send + Sync + 'static {
    /// An RPC-style request. The application processes it and sends
    /// a DATAGRAM_REPLY with the same correlation message_id.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the application does not take it.
    fn on_request(
        &self,
        info: &ConnectionInfo,
        message_id: uuid::Uuid,
        sender_clearance: Clearance,
        payload: Bytes,
    ) -> Delivery;

    /// A reliable notification. Acknowledged at the protocol level;
    /// no semantic reply expected from the application.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the application does not take it.
    fn on_notify(
        &self,
        info: &ConnectionInfo,
        message_id: uuid::Uuid,
        sender_clearance: Clearance,
        payload: Bytes,
    ) -> Delivery;

    /// A pub-sub event that matched a subscription and passed conditions.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the application does not take it.
    fn on_publish(
        &self,
        info: &ConnectionInfo,
        subscription_id: uuid::Uuid,
        topic_hash: &[u8; 32],
        event_seq: u32,
        payload: Bytes,
    ) -> Delivery;

    /// A reply to a previously-sent DATAGRAM_REQUEST.
    fn on_reply(
        &self,
        info: &ConnectionInfo,
        message_id: uuid::Uuid,
        correlation_id: uuid::Uuid,
        status_phase: u32,
        payload: Bytes,
    );

    /// The peer refused the datagram `rejected_message_id` of ours: its
    /// transport or its application did not take it (CHANNEL_NACK), or its
    /// application rejected it after taking it (DATAGRAM_REJECT).
    fn on_reject(
        &self,
        info: &ConnectionInfo,
        rejected_message_id: uuid::Uuid,
        reason_code: FailureCode,
        detail: &str,
    );

    /// An inbound bulk transfer (the peer's, on `stream_id`) completed: every
    /// chunk is in and the content hash and byte count are verified. Called
    /// after `on_bulk_chunk` has returned for every chunk of it, and once.
    /// The sender may hear of the completion (STREAM_ACK) before this is
    /// called: the acknowledgement says the transport holds the transfer
    /// verified, not that the application has taken it.
    fn on_bulk_complete(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        total_bytes: u64,
        total_chunks: u32,
    );

    /// An inbound bulk transfer (the peer's, on `stream_id`) failed: its
    /// chunks do not prove it, a chunk was refused, or it was cancelled,
    /// reset or abandoned; the chunks given for it are not the transfer.
    /// Called after `on_bulk_chunk` has returned for every chunk of it that
    /// was given, and once.
    fn on_bulk_failed(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        reason: &str,
    );

    /// Our outbound bulk transfer on `stream_id` was acknowledged
    /// (STREAM_ACK): the peer holds all of it, verified.
    fn on_bulk_acknowledged(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        total_bytes: u64,
        total_chunks: u32,
    );

    /// Our outbound bulk transfer on `stream_id` was refused by the peer
    /// (STREAM_NACK) with `reason_code` at chunk `chunk_index`.
    fn on_bulk_refused(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    );

    /// A decrypted chunk of an inbound transfer. Called for a transfer's
    /// chunks in index order, each once, on a task of its own: while it
    /// has not returned, the chunk's receive buffer is held and the
    /// sender is held back, and no later chunk or end of the stream's
    /// transfer is told. The transfer's end follows its last chunk
    /// (`on_bulk_complete`, `on_bulk_failed`).
    fn on_bulk_chunk(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        chunk_index: u32,
        data: &[u8],
    );

    /// A batched acknowledgement of one or more message IDs.
    /// The client uses this to resolve pending send_request waiters.
    /// The server uses this for protocol-level bookkeeping.
    fn on_ack(
        &self,
        info: &ConnectionInfo,
        message_ids: &[uuid::Uuid],
    );

    /// Connection lifecycle state changed.
    fn on_connection_state_change(
        &self,
        info: &ConnectionInfo,
        old_phase: ConnectionPhase,
        new_phase: ConnectionPhase,
    );

    /// A shared-memory arena slot was published (Tier 2 streaming).
    /// `data` is a zero-copy slice into the mmap'd arena — do not hold
    /// past the callback return. The transport sends SlotRelease after
    /// this callback returns.
    fn on_arena_write(
        &self,
        info: &ConnectionInfo,
        shmref: &crate::v4::streaming::shared_arena::SharedMemRef,
        data: &[u8],
    );

    /// A DMA-BUF arrived (Tier 3 GPU pass-through): its description, its
    /// descriptor, and its fence's when the sender attached one. The
    /// descriptors are the application's from here, for GPU import; a
    /// router that does not keep them closes them by returning.
    fn on_dmabuf_ref(
        &self,
        info: &ConnectionInfo,
        dmabuf: &crate::v4::streaming::dmabuf::DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    );
}
