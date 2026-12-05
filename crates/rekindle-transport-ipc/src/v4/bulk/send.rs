//! Bulk send pipeline — rayon-parallel encryption, unordered wire emission.
//!
//! Rayon workers fill pre-allocated WireBuf from the wire buffer freelist,
//! wrap in BulkFrame::Pooled, and send directly to the write task.
//! When the write task drops the BulkFrame, the inner Vec returns to
//! the freelist. Zero allocator pressure in steady state.
//!
//! Safety: pool.spawn(), NEVER pool.scope(). Scope deadlocks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::{mpsc, oneshot};

use crate::v4::bulk::{SentChunk, SentChunkQueue};
use crate::v4::codec::stream::open as open_codec;
use crate::v4::io::control_loop::fin::PendingFin;
use crate::v4::io::encode::{FrameEncoder, StreamSeal};
use crate::v4::bulk::class::Class;
use crate::v4::bulk::pool::WireBufPool;
use crate::v4::bulk::recv::Pipeline;
use crate::v4::bulk::workers::Workers;
use crate::v4::io::lane_channels::BulkFrame;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::constants::{AEAD_TAG_LEN, MAX_BODY_LEN_DATA, STREAM_HEADER_LEN};
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, Payload, STREAM_HEADROOM};

/// The outbound transfers being dispatched, by stream: each with the flag
/// that stops it. Shared by every clone of a connection's [`BulkSender`]
/// and by its Data lane, which stops a transfer the peer refused
/// (STREAM_NACK).
#[derive(Clone, Default)]
pub struct InFlight {
    transfers: Arc<parking_lot::Mutex<std::collections::HashMap<u8, Arc<AtomicBool>>>>,
    /// Woken at every stop: a transfer waiting for a send buffer stops
    /// waiting.
    stopping: Arc<tokio::sync::Notify>,
}

impl InFlight {
    /// Stop the transfer being dispatched on `stream_id`, if any: it sends
    /// no chunk it has not yet sequenced, and no STREAM_FIN.
    pub fn stop(&self, stream_id: u8) {
        if let Some(flag) = self.transfers.lock().get(&stream_id) {
            flag.store(true, Ordering::Release);
            self.stopping.notify_waiters();
        }
    }

    fn begin(&self, stream_id: u8) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.transfers.lock().insert(stream_id, Arc::clone(&flag));
        flag
    }

    /// End the registration of the transfer `flag` belongs to, unless a
    /// later transfer on the stream has taken its place.
    pub(crate) fn end(&self, stream_id: u8, flag: &Arc<AtomicBool>) {
        let mut transfers = self.transfers.lock();
        if transfers.get(&stream_id).is_some_and(|current| Arc::ptr_eq(current, flag)) {
            transfers.remove(&stream_id);
        }
    }

    /// `wanted`, unless the transfer `stopped` belongs to is stopped
    /// before it completes: `None` then, and `wanted` is dropped.
    async fn unless_stopped<T>(&self, stopped: &AtomicBool, wanted: impl std::future::Future<Output = T>) -> Option<T> {
        tokio::pin!(wanted);
        loop {
            let stop = self.stopping.notified();
            tokio::pin!(stop);
            // Registered before the flag is read: a stop between the read
            // and the wait is not missed. Whether a wake was already
            // pending does not matter: the flag is read next either way.
            let _ = stop.as_mut().enable();
            if stopped.load(Ordering::Acquire) {
                return None;
            }
            tokio::select! {
                biased;
                got = &mut wanted => return Some(got),
                // Some transfer of this connection stopped: the flag says
                // whether it was this one.
                () = &mut stop => {}
            }
        }
    }
}

/// How many of one session's chunks are with the workers at once, per
/// worker thread: enough that no worker waits on this session's dispatch
/// loop, and no more, so a session does not take send buffers faster than
/// the workers seal what is in them.
pub const SEALING_PER_WORKER: usize = 2;

/// Sends bulk payload data via the rayon parallel encryption pipeline.
#[derive(Clone)]
pub struct BulkSender {
    encoder: Arc<FrameEncoder>,
    workers: Workers,
    /// BulkFrame → crossbeam → write task.
    bulk_wire_tx: crossbeam::channel::Sender<BulkFrame>,
    /// Sealed chunks → Data lane (outbound audit chain, chunk → packet
    /// record). Lock-free push from rayon, TokioWake notification.
    sent_chunks: SentChunkQueue,
    /// The Control lane's commands: STREAM_OPEN is sent, and confirmed
    /// sent, before its transfer's chunks.
    command_tx: mpsc::Sender<ControlCommand>,
    /// PendingFin → control loop (signals when to emit STREAM_FIN).
    pending_fin_tx: mpsc::Sender<PendingFin>,
    /// The process's send buffers, and the class this session takes its
    /// turn for them under.
    wire_pool: WireBufPool,
    class: Class,
    /// This session's chunks with the workers: at most
    /// [`SEALING_PER_WORKER`] per worker thread. A bound on one session,
    /// not a queue among sessions: those take their turns in the pool and
    /// the workers.
    sealing: Arc<tokio::sync::Semaphore>,
    /// The transfers being dispatched, each stoppable.
    in_flight: InFlight,
    /// The chunks sequenced and not yet sealed.
    pipeline: Pipeline,
}

impl BulkSender {
    pub fn new(
        encoder: Arc<FrameEncoder>,
        workers: Workers,
        bulk_wire_tx: crossbeam::channel::Sender<BulkFrame>,
        sent_chunks: SentChunkQueue,
        command_tx: mpsc::Sender<ControlCommand>,
        pending_fin_tx: mpsc::Sender<PendingFin>,
        wire_pool: WireBufPool,
        class: Class,
    ) -> Self {
        let sealing = Arc::new(tokio::sync::Semaphore::new(workers.threads() * SEALING_PER_WORKER));
        Self {
            encoder, workers,
            bulk_wire_tx, sent_chunks, command_tx, pending_fin_tx,
            wire_pool,
            class,
            sealing,
            in_flight: InFlight::default(),
            pipeline: Pipeline::new(),
        }
    }

    /// A view of whether chunks are sequenced and not yet sealed: such a
    /// chunk's sequence is absent from the outbound audit chain without
    /// being missing.
    #[must_use]
    pub fn pipeline(&self) -> Pipeline {
        self.pipeline.clone()
    }

    /// The transfers this sender is dispatching (for the Data lane, which
    /// stops one the peer refused).
    #[must_use]
    pub fn in_flight(&self) -> InFlight {
        self.in_flight.clone()
    }

    /// Stop the transfer being dispatched on `stream_id` (cancelled by the
    /// application): see [`InFlight::stop`].
    pub fn stop(&self, stream_id: u8) {
        self.in_flight.stop(stream_id);
    }


    /// Send `payload` as transfer `transfer_id` on `stream_id`: the caller
    /// names the transfer, so it can cancel it (STREAM_CANCEL) and match its
    /// acknowledgement while the send is in flight. Returns once every chunk
    /// is dispatched, with the chunk count.
    ///
    /// The payload is the caller's buffer, shared, not copied: the hash
    /// worker reads it through a second handle, and each chunk is copied
    /// once, into the packet it is sealed in.
    ///
    /// # Errors
    ///
    /// `PayloadTooLarge` before anything is sent; `Stopped` when the
    /// transfer was stopped ([`Self::stop`], or refused by the peer) before
    /// all of it was dispatched; `ConnectionLost`.
    pub async fn send(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: Bytes,
        clearance: Clearance,
    ) -> Result<u32, BulkSendError> {
        let stopped = self.in_flight.begin(stream_id);
        let result = self.send_inner(stream_id, transfer_id, &payload, clearance, &stopped).await;
        // A multi-chunk transfer stays stoppable until its STREAM_FIN: the
        // Data lane ends its registration then. Every other end is here.
        if !matches!(result, Ok(chunks) if chunks > 1) {
            self.in_flight.end(stream_id, &stopped);
        }
        result
    }

    async fn send_inner(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: &Bytes,
        clearance: Clearance,
        stopped: &Arc<AtomicBool>,
    ) -> Result<u32, BulkSendError> {
        let chunk_size: usize = (MAX_BODY_LEN_DATA as usize) - STREAM_HEADER_LEN - AEAD_TAG_LEN;
        // A chunk index is a u32 on the wire: a payload of more chunks is
        // refused before anything is sent.
        let chunk_count = u32::try_from(payload.chunks(chunk_size).count())
            .map_err(|_| BulkSendError::PayloadTooLarge { bytes: payload.len() })?;
        let total_bytes = u64::try_from(payload.len()).map_err(|_| BulkSendError::PayloadTooLarge { bytes: payload.len() })?;

        // Merkle content hash — computed off the tokio thread to avoid blocking
        // the executor during the ~1.6ms BLAKE3 hash of a 16 MiB payload. The
        // worker reads the payload through its own handle to the buffer.
        let payload_owned = payload.clone();
        let hash_chunk_size = chunk_size;
        let hash_stream_id = stream_id;
        let (hash_tx, hash_rx) = tokio::sync::oneshot::channel();
        self.workers.spawn(self.class, move || {
            tracing::debug!(stream_id = hash_stream_id, "bulk_send: hash worker entered");
            let mut content_hasher = blake3::Hasher::new();
            for (i, chunk) in payload_owned.chunks(hash_chunk_size).enumerate() {
                let digest = *blake3::hash(chunk).as_bytes();
                tracing::debug!(
                    stream_id = hash_stream_id, chunk_index = i, chunk_len = chunk.len(),
                    digest = %hex::encode(&digest[..8]),
                    "bulk_send: sender chunk digest"
                );
                content_hasher.update(&digest);
            }
            let root = *content_hasher.finalize().as_bytes();
            tracing::debug!(stream_id = hash_stream_id, root = %hex::encode(&root[..8]), "bulk_send: hash worker complete — Merkle root sent");
            let _ = hash_tx.send(root);
        });
        let content_hash = hash_rx.await.map_err(|_| BulkSendError::ConnectionLost)?;
        tracing::debug!(
            stream_id, chunk_count,
            content_hash = %hex::encode(&content_hash[..8]),
            "bulk_send: sender Merkle root (computed off-tokio-thread)"
        );

        tracing::info!(stream_id, chunk_count, total_bytes = payload.len(), "bulk_send: starting");

        // ── Step 1: STREAM_OPEN → control loop (sequenced) ──────────
        let open = open_codec::StreamOpenPayload {
            transfer_id,
            expected_total_bytes: total_bytes,
            expected_chunk_count: chunk_count,
            chunk_size: u32::try_from(chunk_size).expect("a chunk fits MAX_BODY_LEN_DATA, a u32"),
            content_hash,
            lineage_kind: 0x01,
            dedup_hint: 0x03,
            clearance_required: clearance,
            conditions: &[],
        };
        let open_payload = Payload::try_write(|buf| open_codec::encode(&open, buf))
            .expect("an OPEN without conditions encodes: only conditions beyond u32::MAX bytes are refused");

        let (confirm_tx, confirm_rx) = oneshot::channel();
        self.command_tx.send(ControlCommand::Send {
            frame: OutboundFrame::Data {
                stream_id,
                kind: StreamKind::Open,
                chunk_index: 0,
                payload: open_payload,
            },
            sent: confirm_tx,
        }).await.map_err(|e| {
            tracing::error!(stream_id, "bulk_send: STREAM_OPEN not queued — the Control lane has ended: {e}");
            BulkSendError::ConnectionLost
        })?;
        tracing::debug!(stream_id, "bulk_send: STREAM_OPEN queued, awaiting confirmation");

        confirm_rx.await.map_err(|e| {
            tracing::error!(stream_id, "bulk_send: confirm_rx failed (STREAM_OPEN) — control loop dropped oneshot without confirming: {e}");
            BulkSendError::ConnectionLost
        })?;
        tracing::debug!(stream_id, "bulk_send: STREAM_OPEN confirmed");

        // ── Step 2: Spawn rayon workers for each chunk ──────────────
        let mut last_chunk_seq: u64 = 0;

        // Clone senders once before the loop — avoids per-chunk atomic
        // refcount increment (LOCK XADD on x86, LDADD on ARM) inside the
        // hot dispatch path.
        let wire_tx = self.bulk_wire_tx.clone();
        let sent_chunks = Arc::clone(&self.sent_chunks);

        for (cidx, chunk) in (0..chunk_count).zip(payload.chunks(chunk_size)) {
            // Checked before the chunk takes a session_seq: every sequence
            // taken is sent, so the outbound audit chain has no gap.
            if stopped.load(Ordering::Acquire) {
                tracing::info!(stream_id, %transfer_id, chunk_index = cidx, "bulk_send: transfer stopped");
                return Err(BulkSendError::Stopped);
            }

            // FIN_FOLLOWS: a single-chunk transfer's only payload frame
            // ends it; the receiver verifies and acknowledges without a
            // separate STREAM_FIN.
            let header_flags = if chunk_count == 1 { crate::v4::wire::header::flags::FIN_FOLLOWS } else { 0 };

            let chunk_wire_tx = wire_tx.clone();
            let chunk_sent_chunks = Arc::clone(&sent_chunks);

            // This session's place with the workers, taken before its
            // send buffer: it holds no buffer it has no worker for.
            let permit = Arc::clone(&self.sealing)
                .acquire_owned()
                .await
                .expect("a sender's sealing semaphore is never closed");

            // The chunk's one copy: into the packet it is sealed in, after
            // the room for its envelope and header.
            // Waits while every send buffer is in use: with the workers,
            // on the wire, or retained until the peer acknowledges it. A
            // transfer stopped meanwhile stops waiting, and no sequence is
            // taken for the chunk.
            let acquired = self
                .in_flight
                .unless_stopped(stopped, self.wire_pool.acquire(StreamSeal::wire_len(chunk.len()), self.class))
                .await;
            let Some(mut wire_buf) = acquired else {
                tracing::info!(stream_id, %transfer_id, chunk_index = cidx, "bulk_send: transfer stopped");
                return Err(BulkSendError::Stopped);
            };
            {
                let wire = wire_buf.inner_mut();
                wire.resize(STREAM_HEADROOM, 0);
                wire.extend_from_slice(chunk);
            }

            // The chunk's sequence and keys are taken here, in chunk order,
            // once nothing it needs is left to wait for but a worker; the
            // worker seals under them whatever is installed by then. From
            // here until its link is with the Data lane the sequence is in
            // the sealing pipeline: absent from the outbound audit chain,
            // and not missing.
            let sealing = self.pipeline.enter();
            let seal = self.encoder.stream_seal(stream_id, StreamKind::Payload, cidx, header_flags, chunk.len());
            let seq = seal.session_seq;
            last_chunk_seq = seq;
            tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, chunk_len = chunk.len(), "bulk_send: chunk sequenced");

            self.workers.spawn(self.class, move || {
                let link_input = seal.seal(wire_buf.inner_mut());

                // Release permit BEFORE channel sends. CPU work (seal + hash)
                // is complete. Holding the permit during try_send would block
                // new dispatches while waiting on channel capacity.
                drop(permit);

                // The sent chunk (its audit link, its packet) MUST be pushed
                // before the wire frame. If the queue is full (structurally
                // impossible when capacity >= inflight permits), the wire
                // frame is NOT sent — the chunk is dropped, the receiver's
                // reassembler never completes, and the outbound audit chain
                // stalls, ending the session.
                crate::v4::bulk::counters::DIAG_AUDIT_OUTBOUND_PUSHES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let sent = SentChunk { stream_id, chunk_index: cidx, link: link_input, sealing };
                let audit_result = chunk_sent_chunks.try_push(seq, sent);
                if audit_result.is_err() {
                    crate::v4::bulk::counters::DIAG_AUDIT_OUTBOUND_PUSH_FAILURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    tracing::error!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: audit link push FAILED — queue full");
                    return;
                }
                tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: audit link pushed OK");

                let wire_result = chunk_wire_tx.try_send(BulkFrame::Pooled(wire_buf));
                if wire_result.is_err() {
                    tracing::error!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: wire frame send FAILED — channel closed");
                    return;
                }
                tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: wire frame sent to write task");
            });
        }

        // ── Step 3: PendingFin → control loop (multi-chunk only) ────
        // Single-chunk transfers use FIN_FOLLOWS — no separate FIN frame,
        // no PendingFin, no emit_stream_fin. The receiver verifies on
        // PAYLOAD arrival and ACKs immediately.
        if stopped.load(Ordering::Acquire) {
            return Err(BulkSendError::Stopped);
        }
        if chunk_count > 1 {
            self.pending_fin_tx.send(PendingFin {
                stream_id,
                chunk_count,
                total_bytes,
                content_hash,
                bulk_wire_tx: self.bulk_wire_tx.clone(),
                last_chunk_seq,
                stopped: Arc::clone(stopped),
            }).await.map_err(|e| {
                tracing::error!(stream_id, chunk_count, "bulk_send: pending_fin_tx.send failed — control loop receiver dropped: {e}");
                BulkSendError::ConnectionLost
            })?;

            tracing::debug!(stream_id, chunk_count, last_chunk_seq, "bulk_send: PendingFin sent to Data lane");
        } else {
            tracing::debug!(stream_id, "bulk_send: single-chunk FIN_FOLLOWS — no PendingFin");
        }

        tracing::debug!(stream_id, chunk_count, last_chunk_seq, "bulk_send: send() returning OK");
        Ok(chunk_count)
    }
}

#[derive(Debug)]
pub enum BulkSendError {
    ConnectionLost,
    /// The payload has more chunks than a u32 chunk index can name.
    PayloadTooLarge { bytes: usize },
    /// The transfer was stopped (cancelled, or refused by the peer) before
    /// all of it was dispatched.
    Stopped,
}
