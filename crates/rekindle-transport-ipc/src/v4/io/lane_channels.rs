//! Priority-separated channels for wire bytes to the write task.
//!
//! Five channels: Control > Audit > Handoff > Data (lifecycle) > Bulk (payload).
//!
//! All five channels are crossbeam bounded. `send()` is sync `try_send()` —
//! non-blocking, safe from async context on every platform. The callers
//! (control loop, drain_outbound) never `.await` on lane sends. The
//! `SendError` enum is the stable contract — callers match on `ChannelFull`
//! vs `ChannelClosed` and never know the underlying channel implementation.
//!
//! On Linux (io_uring): the uring write task consumes crossbeam receivers
//! directly via `Select::new()`. Zero bridge threads on the write path.
//!
//! The bulk channel carries `BulkFrame` — either a pooled `WireBuf` (payload
//! chunks, returning to its pool on Drop, `bulk::pool`) or a plain `Vec<u8>` (FIN and
//! other lifecycle frames). The write task Derefs to `&[u8]` regardless of
//! variant. Small-frame channels carry `Vec<u8>`.
//!
//! Shutdown sequence:
//! 1. Control loop exits → `LaneChannels` dropped → crossbeam senders dropped
//! 2. Write task's crossbeam `recv()` returns `Err(Disconnected)`
//! 3. Write task exits → socket closed → peer gets EOF

use std::ops::Deref;

use crate::v4::bulk::pool::WireBuf;
use crate::v4::wire::lane::Lane;

// ---------------------------------------------------------------------------
// PooledPlaintext — a bulk chunk opened in the buffer it was received into
// ---------------------------------------------------------------------------

/// A bulk chunk's plaintext: the part of its packet's pooled buffer the
/// chunk was decrypted in. The read task received the packet's body into
/// the buffer and a worker opened it there, so the bytes an application
/// reads were written once, by the kernel, and transformed in place. The
/// buffer returns to its pool when this is dropped.
pub struct PooledPlaintext {
    buf: WireBuf,
    plaintext: std::ops::Range<usize>,
}

impl PooledPlaintext {
    /// The plaintext at `plaintext` within `buf`.
    ///
    /// # Panics
    ///
    /// When `plaintext` is not within `buf`.
    #[must_use]
    pub fn new(buf: WireBuf, plaintext: std::ops::Range<usize>) -> Self {
        assert!(plaintext.start <= plaintext.end && plaintext.end <= buf.len(), "the plaintext lies within its buffer");
        Self { buf, plaintext }
    }
}

impl Deref for PooledPlaintext {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.buf[self.plaintext.clone()]
    }
}

// ---------------------------------------------------------------------------
// PlaintextBuf — the pipeline buffer type for decrypted chunk data
// ---------------------------------------------------------------------------

/// A decrypted plaintext buffer: a bulk chunk in its pooled buffer, or a
/// view of the buffer of a frame decrypted inline.
///
/// The reassembler, delivery pipeline, and application all see `&[u8]`
/// via Deref. When the application drops the chunk, a pooled buffer cycles
/// back to the freelist and an inline frame's buffer is freed.
pub enum PlaintextBuf {
    /// From the bulk decrypt pipeline — its buffer returns to the pool on
    /// Drop.
    Pooled(PooledPlaintext),
    /// An inline frame's decrypted buffer, shared, not copied.
    Owned(bytes::Bytes),
}

impl Deref for PlaintextBuf {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pooled(pooled) => pooled,
            Self::Owned(bytes) => bytes,
        }
    }
}

impl AsRef<[u8]> for PlaintextBuf {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl PlaintextBuf {
    /// Length of the plaintext.
    pub fn len(&self) -> usize {
        self.deref().len()
    }

    /// Whether the buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The same bytes in a buffer no pool waits for: a copy of a pooled
    /// chunk, whose buffer returns to its pool; an inline frame's buffer as
    /// it is. For a chunk that is to be kept for an unbounded time, which
    /// must not keep the read task from its next buffer.
    #[must_use]
    pub fn detached(self) -> Self {
        match self {
            Self::Pooled(pooled) => Self::Owned(bytes::Bytes::copy_from_slice(&pooled)),
            owned @ Self::Owned(_) => owned,
        }
    }
}

static_assertions::assert_impl_all!(PlaintextBuf: Send);

// ---------------------------------------------------------------------------
// BulkFrame — the bulk channel payload type
// ---------------------------------------------------------------------------

/// A frame on the bulk wire channel. Either a pooled wire buffer (payload
/// chunks from BulkSender) or a plain Vec<u8> (FIN and other lifecycle
/// frames). The write task Derefs to `&[u8]` regardless of variant.
pub enum BulkFrame {
    /// Payload chunk — self-returning to the wire buffer freelist on Drop.
    Pooled(WireBuf),
    /// Lifecycle frame (FIN, CANCEL) — plain bytes, dropped normally.
    Plain(Vec<u8>),
}

impl Deref for BulkFrame {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Self::Pooled(wb) => wb,
            Self::Plain(v) => v,
        }
    }
}

impl AsRef<[u8]> for BulkFrame {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Pooled(wb) => wb.as_ref(),
            Self::Plain(v) => v,
        }
    }
}

static_assertions::assert_impl_all!(BulkFrame: Send);

// ---------------------------------------------------------------------------
// SendError
// ---------------------------------------------------------------------------

/// Errors from lane channel send operations.
#[derive(Debug)]
pub enum SendError {
    /// The write task is alive but behind — channel at capacity.
    ChannelFull,
    /// The write task has exited — all receivers dropped.
    ChannelClosed,
}

impl<T> From<crossbeam::channel::TrySendError<T>> for SendError {
    fn from(e: crossbeam::channel::TrySendError<T>) -> Self {
        match e {
            crossbeam::channel::TrySendError::Full(_) => Self::ChannelFull,
            crossbeam::channel::TrySendError::Disconnected(_) => Self::ChannelClosed,
        }
    }
}

impl<T> From<crossbeam::channel::SendError<T>> for SendError {
    fn from(_: crossbeam::channel::SendError<T>) -> Self {
        Self::ChannelClosed
    }
}

// ---------------------------------------------------------------------------
// LaneChannels / BulkWireSender / LaneReceivers
// ---------------------------------------------------------------------------

/// Small-frame sender — cloneable for distribution to lane tasks.
///
/// Each lane task, audit merge task, and drain pipeline needs to send
/// outbound wire bytes to the write task. crossbeam::channel::Sender is
/// Clone (Arc-based internally), so cloning LaneChannels is 4 atomic
/// increments — no allocation, no contention.
#[derive(Clone)]
pub struct LaneChannels {
    control_tx: crossbeam::channel::Sender<Vec<u8>>,
    audit_tx: crossbeam::channel::Sender<Vec<u8>>,
    handoff_tx: crossbeam::channel::Sender<Vec<u8>>,
    data_tx: crossbeam::channel::Sender<Vec<u8>>,
}

/// Bulk-frame sender — cloned into rayon workers via BulkSender.
#[derive(Clone)]
pub struct BulkWireSender {
    crossbeam_tx: crossbeam::channel::Sender<BulkFrame>,
}

impl BulkWireSender {
    /// Non-blocking send. Returns immediately on Full or Closed.
    /// Rayon workers MUST NOT block — a blocked worker starves the pool.
    /// The inflight_sem ensures at most `rayon_workers × 2` items are
    /// in-flight simultaneously, so the channel should never be full
    /// unless the write task is dead.
    pub fn send(&self, frame: BulkFrame) -> Result<(), SendError> {
        self.crossbeam_tx
            .try_send(frame)
            .map_err(Into::into)
    }

    /// Extract the underlying crossbeam sender.
    pub fn into_crossbeam_sender(self) -> crossbeam::channel::Sender<BulkFrame> {
        self.crossbeam_tx
    }
}

/// Receiver side — owned by the write task.
pub struct LaneReceivers {
    pub control_rx: crossbeam::channel::Receiver<Vec<u8>>,
    pub audit_rx: crossbeam::channel::Receiver<Vec<u8>>,
    pub handoff_rx: crossbeam::channel::Receiver<Vec<u8>>,
    pub data_rx: crossbeam::channel::Receiver<Vec<u8>>,
    pub bulk_rx: crossbeam::channel::Receiver<BulkFrame>,
}


impl LaneChannels {
    /// Create all five channels as crossbeam bounded.
    pub fn new(capacity: usize) -> (Self, BulkWireSender, LaneReceivers) {
        let (control_tx, control_rx) = crossbeam::channel::bounded(capacity);
        let (audit_tx, audit_rx) = crossbeam::channel::bounded(capacity);
        let (handoff_tx, handoff_rx) = crossbeam::channel::bounded(capacity);
        let (data_tx, data_rx) = crossbeam::channel::bounded(capacity);
        let (bulk_tx, bulk_rx) = crossbeam::channel::bounded(capacity);

        (
            Self { control_tx, audit_tx, handoff_tx, data_tx },
            BulkWireSender { crossbeam_tx: bulk_tx },
            LaneReceivers { control_rx, audit_rx, handoff_rx, data_rx, bulk_rx },
        )
    }

    /// Send pre-encoded wire bytes to the correct lane channel.
    pub fn send(&self, lane: Lane, wire_bytes: Vec<u8>) -> Result<(), SendError> {
        match lane {
            Lane::Control => self.control_tx.try_send(wire_bytes)?,
            Lane::Audit => self.audit_tx.try_send(wire_bytes)?,
            Lane::Handoff => self.handoff_tx.try_send(wire_bytes)?,
            Lane::Data => self.data_tx.try_send(wire_bytes)?,
        }
        Ok(())
    }

    /// Send with short async backpressure.
    ///
    /// Retries up to 5 times with exponential backoff (10µs → 160µs, ~310µs total).
    /// If the write task cannot drain one slot in ~310µs, it is dead or fatally
    /// behind — return ChannelFull and let the control loop terminate the session.
    pub async fn send_with_retry(
        &self,
        lane: Lane,
        wire_bytes: Vec<u8>,
    ) -> Result<(), SendError> {
        let tx = match lane {
            Lane::Control => &self.control_tx,
            Lane::Audit => &self.audit_tx,
            Lane::Handoff => &self.handoff_tx,
            Lane::Data => &self.data_tx,
        };

        let mut bytes = wire_bytes;
        match tx.try_send(bytes) {
            Ok(()) => return Ok(()),
            Err(crossbeam::channel::TrySendError::Disconnected(_)) => {
                return Err(SendError::ChannelClosed);
            }
            Err(crossbeam::channel::TrySendError::Full(returned)) => {
                bytes = returned;
            }
        }

        let mut backoff_us = 10u64;
        for _ in 0..5 {
            tokio::time::sleep(std::time::Duration::from_micros(backoff_us)).await;
            match tx.try_send(bytes) {
                Ok(()) => return Ok(()),
                Err(crossbeam::channel::TrySendError::Disconnected(_)) => {
                    return Err(SendError::ChannelClosed);
                }
                Err(crossbeam::channel::TrySendError::Full(returned)) => {
                    bytes = returned;
                    backoff_us *= 2;
                }
            }
        }

        tracing::debug!("lane channel stalled — write task did not drain after 5 retries (~310µs)");
        Err(SendError::ChannelFull)
    }
}
