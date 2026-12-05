//! Bulk receive pipeline — rayon-parallel decryption with reassembly.
//!
//! The read task receives a large Data lane packet's body straight into a
//! pooled buffer ([`BulkReceiver::buffer`]) and hands the buffer here
//! ([`BulkReceiver::dispatch`]). A rayon worker verifies the stream header
//! and opens the chunk where it lies; the same buffer, now holding
//! plaintext, is what the application is delivered. A chunk's bytes are
//! passed over three times, none of them a copy: the kernel's write into
//! the buffer, the audit link's hash of the ciphertext, and the in-place
//! open with the digest of the plaintext.
//!
//! Results are pushed into a DispatchQueue for the Data lane to consume
//! via TokioWake notification. A chunk's inbound audit link is carried on
//! `DecryptedChunk.link_input` and forwarded to audit_merge by the Data
//! lane: one path, one chain.
//!
//! The receiver holds no keys. A worker opens under the keys of the epoch
//! its packet's envelope names, which the read task takes from the frame
//! decoder at dispatch.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use rekindle_transport_buff::adapters::tokio::TokioWake;
use rekindle_transport_buff::{CreditGuard, DispatchQueue};

use crate::v4::audit::chain::LinkInput;
use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::codec::header;
use crate::v4::io::encode::EpochKeys;
use crate::v4::bulk::class::Class;
use crate::v4::bulk::pool::{WireBuf, WireBufPool};
use crate::v4::bulk::workers::Workers;
use crate::v4::io::wake::ReadWake;
use crate::v4::io::lane_channels::{PlaintextBuf, PooledPlaintext};
use crate::v4::wire::constants::{ENVELOPE_LEN, STREAM_HEADER_LEN};
use crate::v4::wire::frame_kind::StreamKind;

/// A decrypted chunk ready for reassembly, OR a fatal error from a rayon worker.
pub enum BulkDecryptResult {
    Chunk(DecryptedChunk),
    Fatal(RecvDispatchError),
}

/// A decrypted chunk ready for reassembly.
pub struct DecryptedChunk {
    pub stream_id: u8,
    pub chunk_index: u32,
    pub plaintext: PlaintextBuf,
    pub kind: StreamKind,
    pub header_flags: u8,
    pub link_input: LinkInput,
    pub chunk_digest: [u8; 32],
    /// The chunk's place in the result queue, freed when the Data lane has
    /// taken the chunk.
    #[expect(dead_code, reason = "held for its Drop, which frees the place")]
    admitted: Option<Admitted>,
}

/// Dispatch errors from the bulk receive pipeline.
#[derive(Debug)]
pub enum RecvDispatchError {
    FrameTooShort { len: usize },
    HeaderMacFailed,
    AeadFailed,
    WorkerPanic,
}

impl std::fmt::Display for RecvDispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FrameTooShort { len } => write!(f, "bulk frame body too short: {len} bytes"),
            Self::HeaderMacFailed => write!(f, "bulk frame HeaderMAC verification failed"),
            Self::AeadFailed => write!(f, "bulk frame AEAD verification failed"),
            Self::WorkerPanic => write!(f, "bulk decrypt rayon worker panicked"),
        }
    }
}

impl std::error::Error for RecvDispatchError {}

type ResultQueue = DispatchQueue<BulkDecryptResult, TokioWake>;

/// How many bulk packets may be between dispatch and the Data lane at
/// once, and so the capacity the result queue needs: an admitted packet's
/// result always has room in it.
pub const MAX_IN_FLIGHT: usize = 64;

/// One bulk packet's place between dispatch and the Data lane, and its
/// bytes in the session's pending-bytes budget
/// ([`BulkReceiver::try_admit`]); both are free again when this drops.
pub struct Admitted {
    in_flight: Arc<AtomicUsize>,
    budget: Arc<CreditGuard>,
    bytes: u64,
    /// The read task's wake: it may be waiting for this place.
    wake: Arc<ReadWake>,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        self.budget.release(self.bytes);
        self.in_flight.fetch_sub(1, Ordering::AcqRel);
        // Freed first, raised after (`io::wake`).
        self.wake.raise();
    }
}

/// Whether any bulk packet is between dispatch and the Data lane
/// ([`BulkReceiver::pipeline`]). Such a packet's sequence is absent from
/// the inbound audit chain without being missing.
#[derive(Clone)]
pub struct Pipeline(Arc<AtomicUsize>);

impl Pipeline {
    /// A pipeline with nothing in it.
    #[must_use]
    pub fn new() -> Self {
        Self(Arc::new(AtomicUsize::new(0)))
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.0.load(Ordering::Acquire) == 0
    }

    /// One more packet is in the pipeline, until what this returns drops.
    #[must_use]
    pub fn enter(&self) -> InPipeline {
        self.0.fetch_add(1, Ordering::AcqRel);
        InPipeline(Arc::clone(&self.0))
    }
}

impl Default for Pipeline {
    fn default() -> Self {
        Self::new()
    }
}

/// One packet's presence in a [`Pipeline`]; it leaves when this drops.
pub struct InPipeline(Arc<AtomicUsize>);

impl Drop for InPipeline {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct BulkReceiver {
    workers: Workers,
    result_queue: Arc<ResultQueue>,
    pool: WireBufPool,
    /// The session's class: its turn for a buffer and for a worker.
    class: Class,
    in_flight: Arc<AtomicUsize>,
    /// The session's budget of bytes received and not yet taken by the
    /// Data lane.
    budget: Arc<CreditGuard>,
    /// The read task's wake, raised when a place in the pipeline is freed.
    wake: Arc<ReadWake>,
}

impl BulkReceiver {
    /// `result_queue` holds at least [`MAX_IN_FLIGHT`] results; at most
    /// `pending_bytes` of packets are in the pipeline at once. `wake` is
    /// the wake of the read task that takes places from this receiver.
    pub(crate) fn new(
        workers: Workers,
        result_queue: Arc<ResultQueue>,
        pool: WireBufPool,
        class: Class,
        pending_bytes: u64,
        wake: Arc<ReadWake>,
    ) -> Self {
        Self {
            workers,
            result_queue,
            pool,
            class,
            in_flight: Arc::new(AtomicUsize::new(0)),
            budget: Arc::new(CreditGuard::new(pending_bytes)),
            wake,
        }
    }

    /// The most bytes the pipeline holds at once: a packet larger than
    /// this is never admitted.
    #[must_use]
    pub fn budget(&self) -> u64 {
        self.budget.ceiling()
    }

    /// A view of whether packets are in the pipeline.
    #[must_use]
    pub fn pipeline(&self) -> Pipeline {
        Pipeline(Arc::clone(&self.in_flight))
    }

    /// Take a place for one more packet of `bytes` on the wire, unless
    /// [`MAX_IN_FLIGHT`] are already between dispatch and the Data lane or
    /// the budget has no room for it. The read task waits for one, on its
    /// wake, instead of reading on: the stream is reliable, so a packet
    /// read and not kept is lost for good, while one left unread holds the
    /// sender back.
    #[must_use]
    pub fn try_admit(&self, bytes: u64) -> Option<Admitted> {
        self.in_flight
            .try_update(Ordering::AcqRel, Ordering::Acquire, |held| (held < MAX_IN_FLIGHT).then_some(held + 1))
            .ok()?;
        if self.budget.try_reserve(bytes) {
            Some(Admitted {
                in_flight: Arc::clone(&self.in_flight),
                budget: Arc::clone(&self.budget),
                bytes,
                wake: Arc::clone(&self.wake),
            })
        } else {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            None
        }
    }

    pub fn wake(&self) -> &TokioWake {
        self.result_queue.wake_sink()
    }

    /// The pool the read task receives large bodies into, and the class
    /// it takes its turn there under ([`WireBufPool::acquire`]), as every
    /// taker does.
    #[must_use]
    pub fn buffers(&self) -> (WireBufPool, Class) {
        (self.pool.clone(), self.class)
    }

    /// Open the packet whose envelope `envelope` verified as `info` and
    /// whose whole body is `body`, under `keys`, on the decrypt pool. The
    /// outcome reaches the Data lane on the result queue, where `admitted`
    /// keeps it a place.
    pub fn dispatch(&self, admitted: Admitted, info: EnvelopeInfo, envelope: [u8; ENVELOPE_LEN], keys: Arc<EpochKeys>, body: WireBuf) {
        let result_queue = Arc::clone(&self.result_queue);
        let session_seq = info.session_seq;
        self.workers.spawn(self.class, move || {
            // Caught here, not by the workers: a chunk that is not opened
            // must still be reported to the Data lane.
            let opened = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| open_chunk(&info, &envelope, &keys, body)));
            let result = match opened {
                Ok(Ok(chunk)) => BulkDecryptResult::Chunk(DecryptedChunk { admitted: Some(admitted), ..chunk }),
                Ok(Err(error)) => {
                    tracing::error!(session_seq, %error, "bulk_recv: chunk refused");
                    BulkDecryptResult::Fatal(error)
                }
                Err(panic) => {
                    tracing::error!(session_seq, panic = crate::v4::io::panic_message(&*panic), "bulk_recv: decrypt worker panicked");
                    BulkDecryptResult::Fatal(RecvDispatchError::WorkerPanic)
                }
            };
            deliver(&result_queue, session_seq, result);
        });
    }
}

/// Hand `result` to the Data lane. Every dispatched packet was admitted
/// ([`BulkReceiver::try_admit`]), so the queue has room for its result; a
/// queue without it has lost that invariant, and with it either a chunk of
/// a reliable stream or the report of a forged one, so the process aborts.
fn deliver(queue: &ResultQueue, session_seq: u64, result: BulkDecryptResult) {
    if queue.try_push(session_seq, result).is_err() {
        let _ = std::io::Write::write_fmt(
            &mut std::io::stderr(),
            format_args!("FATAL: an admitted bulk packet's result has no place, session_seq={session_seq}. Aborting.\n"),
        );
        std::process::abort();
    }
}

/// Verify the stream header of `body` and open its chunk where it lies.
fn open_chunk(
    info: &EnvelopeInfo,
    envelope: &[u8; ENVELOPE_LEN],
    keys: &EpochKeys,
    mut body: WireBuf,
) -> Result<DecryptedChunk, RecvDispatchError> {
    // The link is of the packet as it arrived: taken before the open
    // overwrites the ciphertext.
    let link_input = LinkInput::of_frame(info, envelope, &body);

    let len = body.len();
    let (header_bytes, sealed) = body
        .inner_mut()
        .split_first_chunk_mut::<STREAM_HEADER_LEN>()
        .ok_or(RecvDispatchError::FrameTooShort { len })?;
    let header = header::parse_header(header_bytes, &keys.header_key).map_err(|_| RecvDispatchError::HeaderMacFailed)?;
    let plaintext_len = keys
        .cipher
        .open_in_place(header.nonce, envelope, Some(&*header_bytes), sealed)
        .map_err(|_| RecvDispatchError::AeadFailed)?;

    let plaintext = PooledPlaintext::new(body, STREAM_HEADER_LEN..STREAM_HEADER_LEN + plaintext_len);
    let chunk_digest = *blake3::hash(&plaintext).as_bytes();
    Ok(DecryptedChunk {
        stream_id: header.stream_id,
        chunk_index: header.chunk_index,
        plaintext: PlaintextBuf::Pooled(plaintext),
        kind: header.frame_kind,
        header_flags: header.header_flags,
        link_input,
        chunk_digest,
        admitted: None,
    })
}
