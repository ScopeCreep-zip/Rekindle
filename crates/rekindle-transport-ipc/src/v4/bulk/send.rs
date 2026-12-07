//! Bulk send pipeline — rayon-parallel encryption, unordered wire emission.
//!
//! Workers seal each chunk in a pooled send buffer (`WireBuf`) and send
//! the buffer itself to the write task; when the write task lets it go it
//! returns to its pool. Zero allocator pressure in steady state.
//!
//! Safety: pool.spawn(), NEVER pool.scope(). Scope deadlocks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use tokio::sync::{mpsc, oneshot};

use crate::v4::bulk::{SentChunk, SentChunkQueue};
use crate::v4::io::encode::{FrameEncoder, StreamSeal};
use crate::v4::stream::inbound::Announced;
use crate::v4::bulk::class::Class;
use crate::v4::bulk::pool::WireBufPool;
use crate::v4::bulk::recv::Pipeline;
use crate::v4::bulk::workers::Workers;
use crate::v4::io::lane_channels::BulkWireSender;
use crate::v4::stream::flow_control::{Credit, SendWindow};
use crate::v4::stream::resume::Held;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::constants::{
    AEAD_TAG_LEN, INITIAL_SESSION_CREDIT_CHUNKS, INITIAL_STREAM_CREDIT_CHUNKS, MAX_BODY_LEN_DATA, STREAM_HEADER_LEN,
};
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, STREAM_HEADROOM};

/// The receiver's answer to a STREAM_RESUME: where the transfer continues
/// from, or why it is not continued.
type ResumeAnswer = Result<Held, FailureCode>;

/// One outbound transfer being dispatched: what stops it, and the credit
/// its receiver has granted it.
struct Dispatch {
    transfer_id: uuid::Uuid,
    stopped: AtomicBool,
    window: SendWindow,
    /// Where the receiver's answer to this transfer's STREAM_RESUME goes,
    /// while its sender waits for it.
    resuming: parking_lot::Mutex<Option<oneshot::Sender<ResumeAnswer>>>,
}

/// A handle on one outbound transfer being dispatched.
#[derive(Clone)]
pub struct Dispatching(Arc<Dispatch>);

impl Dispatching {
    /// Whether the transfer was stopped: cancelled, refused by the peer,
    /// or its session ended.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.0.stopped.load(Ordering::Acquire)
    }
}

struct Transfers {
    by_stream: std::collections::HashMap<u8, Dispatching>,
    /// The window the peer last stated every transfer starts with
    /// (CHANNEL_CREDIT).
    stream_window: u32,
    /// The session's Data lane has ended: nothing grants, nothing is sent.
    closed: bool,
}

struct Shared {
    transfers: parking_lot::Mutex<Transfers>,
    /// Woken at every stop: a transfer waiting for credit or for a send
    /// buffer stops waiting.
    stopping: tokio::sync::Notify,
    /// The session's credit: chunks of every transfer together.
    session: SendWindow,
}

/// The outbound transfers being dispatched, by stream, and the credit the
/// peer has granted them and the session. Shared by every clone of a
/// connection's [`BulkSender`] and, through its [`Granter`], by its Data
/// lane.
#[derive(Clone)]
pub struct InFlight(Arc<Shared>);

impl Default for InFlight {
    /// No transfer, and the credit a sender has before any grant.
    fn default() -> Self {
        Self(Arc::new(Shared {
            transfers: parking_lot::Mutex::new(Transfers {
                by_stream: std::collections::HashMap::new(),
                stream_window: INITIAL_STREAM_CREDIT_CHUNKS,
                closed: false,
            }),
            stopping: tokio::sync::Notify::new(),
            session: SendWindow::new(INITIAL_SESSION_CREDIT_CHUNKS),
        }))
    }
}

impl InFlight {
    /// The Data lane's hold on these transfers. A connection has one: when
    /// it drops, every transfer stops.
    #[must_use]
    pub fn granter(&self) -> Granter {
        Granter(self.clone())
    }

    /// Stop the transfer being dispatched on `stream_id`, if any: it sends
    /// no chunk it has not yet sequenced.
    pub fn stop(&self, stream_id: u8) {
        if let Some(transfer) = self.0.transfers.lock().by_stream.get(&stream_id) {
            transfer.0.stopped.store(true, Ordering::Release);
            self.0.stopping.notify_waiters();
        }
    }

    /// Stop `transfer`, whichever stream it is on.
    fn stop_transfer(&self, transfer: &Dispatching) {
        transfer.0.stopped.store(true, Ordering::Release);
        self.0.stopping.notify_waiters();
    }

    /// The transfer `transfer_id` on `stream_id` has ended (acknowledged,
    /// refused or cancelled): it is stopped, should anything of it still
    /// be dispatching, and registered no longer. A transfer named that is
    /// not the one on the stream ended before, and nothing changes.
    fn ended(&self, stream_id: u8, transfer_id: uuid::Uuid) {
        let named = {
            let mut transfers = self.0.transfers.lock();
            let is_named = transfers.by_stream.get(&stream_id).is_some_and(|transfer| transfer.0.transfer_id == transfer_id);
            is_named.then(|| transfers.by_stream.remove(&stream_id)).flatten()
        };
        if let Some(transfer) = named {
            self.stop_transfer(&transfer);
        }
    }

    /// Whether the session's Data lane has ended.
    fn is_closed(&self) -> bool {
        self.0.transfers.lock().closed
    }

    /// Register `transfer_id` as the transfer on `stream_id`, with the
    /// window the peer last stated; stopped from the start when the
    /// session's Data lane has ended. `resuming` is where the receiver's
    /// answer goes when the transfer starts with a STREAM_RESUME.
    fn begin(&self, stream_id: u8, transfer_id: uuid::Uuid, resuming: Option<oneshot::Sender<ResumeAnswer>>) -> Dispatching {
        let mut transfers = self.0.transfers.lock();
        let transfer = Dispatching(Arc::new(Dispatch {
            transfer_id,
            stopped: AtomicBool::new(transfers.closed),
            window: SendWindow::new(u64::from(transfers.stream_window)),
            resuming: parking_lot::Mutex::new(resuming),
        }));
        transfers.by_stream.insert(stream_id, transfer.clone());
        transfer
    }

    /// Give `answer` to the sender waiting to continue `transfer_id` on
    /// `stream_id`. Whether one was waiting: none is when the transfer is
    /// not the one on the stream, did not start with a STREAM_RESUME, was
    /// answered already, or its sender gave it up.
    fn resume_answered(&self, stream_id: u8, transfer_id: uuid::Uuid, answer: ResumeAnswer) -> bool {
        let waiting = {
            let transfers = self.0.transfers.lock();
            transfers
                .by_stream
                .get(&stream_id)
                .filter(|transfer| transfer.0.transfer_id == transfer_id)
                .and_then(|transfer| transfer.0.resuming.lock().take())
        };
        waiting.is_some_and(|waiting| waiting.send(answer).is_ok())
    }

    /// End `transfer`'s registration, unless a later transfer on the
    /// stream has taken its place.
    fn end(&self, stream_id: u8, transfer: &Dispatching) {
        let mut transfers = self.0.transfers.lock();
        if transfers.by_stream.get(&stream_id).is_some_and(|current| Arc::ptr_eq(&current.0, &transfer.0)) {
            transfers.by_stream.remove(&stream_id);
        }
    }

    /// Whether the session's Data lane ended with `transfer` still the one
    /// registered on `stream_id`, which is to say unanswered: its
    /// registration then ends here, since no answer will end it.
    fn ended_unanswered(&self, stream_id: u8, transfer: &Dispatching) -> bool {
        let mut transfers = self.0.transfers.lock();
        let unanswered =
            transfers.closed && transfers.by_stream.get(&stream_id).is_some_and(|current| Arc::ptr_eq(&current.0, &transfer.0));
        if unanswered {
            transfers.by_stream.remove(&stream_id);
        }
        unanswered
    }

    /// Credit for one more chunk of `transfer`: of the transfer's window,
    /// then of the session's. Cancel-safe: dropped while it waits for the
    /// second, it gives the first back.
    async fn credit<'a>(&'a self, transfer: &'a Dispatching) -> (Credit<'a>, Credit<'a>) {
        let of_transfer = transfer.0.window.take().await;
        let of_session = self.0.session.take().await;
        (of_transfer, of_session)
    }

    /// `wanted`, unless `transfer` is stopped before it completes: `None`
    /// then, and `wanted` is dropped.
    async fn unless_stopped<T>(&self, transfer: &Dispatching, wanted: impl std::future::Future<Output = T>) -> Option<T> {
        tokio::pin!(wanted);
        loop {
            // Made before the flag is read: a stop between the read and
            // the wait wakes it.
            let stop = self.0.stopping.notified();
            if transfer.is_stopped() {
                return None;
            }
            tokio::select! {
                biased;
                got = &mut wanted => return Some(got),
                // Some transfer of this connection stopped: the flag says
                // whether it was this one.
                () = stop => {}
            }
        }
    }
}

/// The Data lane's hold on a connection's outbound transfers: it applies
/// the peer's grants (CHANNEL_CREDIT, STREAM_CREDIT), gives a transfer
/// that starts with a STREAM_RESUME the peer's answer to it (STREAM_HELD,
/// STREAM_RESUME_DENY), and ends each transfer's registration at the
/// peer's answer to the transfer (STREAM_ACK, STREAM_NACK). When it
/// drops, the lane has ended and no grant will come: every transfer
/// stops, and its sender is told the connection is lost.
pub struct Granter(InFlight);

impl Granter {
    /// The peer stated what it holds of `transfer_id` on `stream_id`
    /// (STREAM_HELD). Whether a sender was waiting on it to continue the
    /// transfer, which it now does from there; when none was, the
    /// statement answers a cancel.
    pub fn held(&self, stream_id: u8, transfer_id: uuid::Uuid, held: Held) -> bool {
        self.0.resume_answered(stream_id, transfer_id, Ok(held))
    }

    /// The peer does not continue `transfer_id` on `stream_id`
    /// (STREAM_RESUME_DENY), for `reason`. Whether a sender was waiting
    /// to continue it, which is now told why it cannot.
    pub fn resume_denied(&self, stream_id: u8, transfer_id: uuid::Uuid, reason: FailureCode) -> bool {
        self.0.resume_answered(stream_id, transfer_id, Err(reason))
    }

    /// See [`InFlight::stop`].
    pub fn stop(&self, stream_id: u8) {
        self.0.stop(stream_id);
    }

    /// The peer answered the transfer `transfer_id` on `stream_id`
    /// (STREAM_ACK, STREAM_NACK): it has ended.
    pub fn answered(&self, stream_id: u8, transfer_id: uuid::Uuid) {
        self.0.ended(stream_id, transfer_id);
    }

    /// The peer granted the session `chunk_limit` and stated the window
    /// its transfers start with. A transfer being dispatched was granted
    /// that window from its start, whatever it was begun with here.
    pub fn granted_session(&self, chunk_limit: u64, stream_window_chunks: u32) {
        self.0 .0.session.raise(chunk_limit);
        let mut transfers = self.0 .0.transfers.lock();
        transfers.stream_window = stream_window_chunks;
        for transfer in transfers.by_stream.values() {
            transfer.0.window.raise(u64::from(stream_window_chunks));
        }
    }

    /// The peer granted the transfer `transfer_id` on `stream_id`
    /// `chunk_limit`. A grant naming another transfer is for one that has
    /// ended, and changes nothing.
    pub fn granted(&self, stream_id: u8, transfer_id: uuid::Uuid, chunk_limit: u32) {
        let transfers = self.0 .0.transfers.lock();
        match transfers.by_stream.get(&stream_id) {
            Some(transfer) if transfer.0.transfer_id == transfer_id => transfer.0.window.raise(u64::from(chunk_limit)),
            Some(_) | None => tracing::debug!(stream_id, %transfer_id, "STREAM_CREDIT for a transfer no longer dispatched"),
        }
    }
}

impl Drop for Granter {
    fn drop(&mut self) {
        let shared = &self.0 .0;
        let mut transfers = shared.transfers.lock();
        transfers.closed = true;
        for transfer in transfers.by_stream.values() {
            transfer.0.stopped.store(true, Ordering::Release);
        }
        drop(transfers);
        shared.stopping.notify_waiters();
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
    /// Sealed chunks, each in its send buffer, to the write task.
    bulk_wire_tx: BulkWireSender,
    /// Sealed chunks → Data lane (outbound audit chain). Lock-free push
    /// from rayon, TokioWake notification.
    sent_chunks: SentChunkQueue,
    /// The Control lane's commands: STREAM_OPEN is sent, and confirmed
    /// sent, before its transfer's chunks.
    command_tx: mpsc::Sender<ControlCommand>,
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
        bulk_wire_tx: BulkWireSender,
        sent_chunks: SentChunkQueue,
        command_tx: mpsc::Sender<ControlCommand>,
        wire_pool: WireBufPool,
        class: Class,
    ) -> Self {
        let sealing = Arc::new(tokio::sync::Semaphore::new(workers.threads() * SEALING_PER_WORKER));
        Self {
            encoder, workers,
            bulk_wire_tx, sent_chunks, command_tx,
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

    /// The Data lane's hold on the transfers this sender dispatches
    /// ([`InFlight::granter`]): the connection's one.
    #[must_use]
    pub fn granter(&self) -> Granter {
        self.in_flight.granter()
    }

    /// Cancel the transfer `transfer_id` on `stream_id`: it sends no chunk
    /// it has not yet sequenced, it is registered no longer, and its
    /// receiver is told (STREAM_CANCEL), in order with the transfer's
    /// STREAM_OPEN. Never waits.
    pub fn cancel(&self, stream_id: u8, transfer_id: uuid::Uuid) {
        self.in_flight.ended(stream_id, transfer_id);
        self.tell(OutboundFrame::stream_cancel(stream_id, transfer_id));
    }

    /// End the transfer `transfer_id` for good, for `reason`: being sent
    /// on `stream_id`, it sends no chunk it has not yet sequenced and is
    /// registered no longer; suspended at its receiver, it is kept there
    /// no longer. The receiver is told (STREAM_RESET), in order with
    /// whatever was sent of the transfer, and a later
    /// [`Self::resume`] of it is refused. Never waits.
    pub fn abandon(&self, stream_id: u8, transfer_id: uuid::Uuid, reason: FailureCode) {
        self.in_flight.ended(stream_id, transfer_id);
        self.tell(OutboundFrame::stream_reset(stream_id, transfer_id, reason));
    }

    /// Queue `frame`, which ends or stops a transfer, behind what the
    /// Control lane has still to send of that transfer.
    fn tell(&self, frame: OutboundFrame) {
        let told = frame.frame_type();
        // Nobody waits for it to be sent.
        let (sent, _) = oneshot::channel();
        if let Err(error) = self.command_tx.try_send(ControlCommand::Send { frame, sent }) {
            tracing::debug!(?told, %error, "bulk_send: not queued");
        }
    }


    /// Offer the transfer `transfer_id` on `stream_id` by naming its
    /// content (STREAM_REFERENCE): `total_bytes` of content both
    /// applications know by `content_hash`. Returns once the offer is on
    /// its way. The receiver answers as it answers a transfer sent in
    /// full: STREAM_ACK when its application holds the content, a
    /// STREAM_NACK when it does not, after which the content is sent with
    /// [`Self::send`] if it is still to be sent.
    ///
    /// # Errors
    ///
    /// `ConnectionLost`.
    pub async fn refer(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        content_hash: [u8; 32],
        total_bytes: u64,
        clearance: Clearance,
    ) -> Result<(), BulkSendError> {
        let frame = OutboundFrame::stream_reference(stream_id, transfer_id, content_hash, total_bytes, clearance);
        let (sent, confirmed) = oneshot::channel();
        self.command_tx.send(ControlCommand::Send { frame, sent }).await.map_err(|_| BulkSendError::ConnectionLost)?;
        confirmed.await.map_err(|_| BulkSendError::ConnectionLost)
    }

    /// Send `payload` as transfer `transfer_id` on `stream_id`: the caller
    /// names the transfer, so it can cancel it (STREAM_CANCEL) and match its
    /// acknowledgement while the send is in flight. Returns once every chunk
    /// is dispatched, with the chunk count. The transfer is announced once,
    /// in its STREAM_OPEN (its bytes, its chunk size, its content hash),
    /// and ends at its last chunk: the receiver answers then (STREAM_ACK,
    /// STREAM_NACK), which is when the transfer is registered no longer.
    ///
    /// A chunk is dispatched only with credit from the receiver, for its
    /// transfer and for the session (`stream::flow_control`): a receiver
    /// whose application does not read holds this back, chunk by chunk,
    /// and holds back nothing else of the session. While it waits for
    /// credit the transfer holds no send buffer and no worker.
    ///
    /// The payload is the caller's buffer, shared, not copied: the hash
    /// worker reads it through a second handle, and each chunk is copied
    /// once, into the packet it is sealed in.
    ///
    /// # Errors
    ///
    /// `PayloadTooLarge` before anything is sent; `Stopped` when the
    /// transfer was stopped ([`Self::cancel`], or refused by the peer)
    /// before all of it was dispatched; `ConnectionLost`.
    pub async fn send(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: Bytes,
        clearance: Clearance,
    ) -> Result<u32, BulkSendError> {
        self.transfer(stream_id, transfer_id, payload, Start::Open { clearance }, None).await
    }

    /// Continue, on `stream_id`, the transfer `transfer_id` of `payload`
    /// that was interrupted before its receiver had all of it: on this
    /// session, when it was cancelled, or on an earlier one with the same
    /// peer, when that session ended under it. The receiver is asked
    /// (STREAM_RESUME, restating what the transfer's STREAM_OPEN
    /// announced) and says how much of the transfer it holds; only the
    /// chunks after that are sent, with the credit, the buffers and the
    /// one copy of [`Self::send`]. Returns once every remaining chunk is
    /// dispatched, with their count; the transfer then ends as one sent
    /// in full does, and its content is proved whole against the digest
    /// announced at its start.
    ///
    /// `payload` must be the content the transfer was begun with: its
    /// size and digest are what the receiver matches the transfer by.
    ///
    /// # Errors
    ///
    /// `ResumeRefused` with the receiver's reason when it does not
    /// continue the transfer (it keeps nothing of it, kept it for less
    /// long than this took, holds it under another announcement, or its
    /// application no longer has what it was given): nothing of it was
    /// sent, and [`Self::send`] sends it anew. Otherwise as
    /// [`Self::send`].
    pub async fn resume(&self, stream_id: u8, transfer_id: uuid::Uuid, payload: Bytes) -> Result<u32, BulkSendError> {
        let (answer, answered) = oneshot::channel();
        self.transfer(stream_id, transfer_id, payload, Start::Resume { answered }, Some(answer)).await
    }

    /// Dispatch the transfer `transfer_id` of `payload` on `stream_id`,
    /// started as `start` says: the one path of [`Self::send`] and
    /// [`Self::resume`].
    async fn transfer(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: Bytes,
        start: Start,
        resuming: Option<oneshot::Sender<ResumeAnswer>>,
    ) -> Result<u32, BulkSendError> {
        let mut abandoned = Abandoned {
            sender: self,
            stream_id,
            transfer_id,
            transfer: self.in_flight.begin(stream_id, transfer_id, resuming),
            armed: true,
        };
        let result = self.send_inner(stream_id, transfer_id, &payload, start, &abandoned.transfer).await;
        abandoned.armed = false;
        // A transfer dispatched whole stays registered until the peer
        // answers it (`Granter::answered`) or it is cancelled. One that
        // was not ends here.
        if result.is_err() {
            self.in_flight.end(stream_id, &abandoned.transfer);
        }
        match result {
            // Stopped by the session's end, not by anyone's choice.
            Err(BulkSendError::Stopped) if self.in_flight.is_closed() => Err(BulkSendError::ConnectionLost),
            // Dispatched whole into a session that ended before the peer
            // answered: no answer is coming.
            Ok(_) if self.in_flight.ended_unanswered(stream_id, &abandoned.transfer) => Err(BulkSendError::ConnectionLost),
            result => result,
        }
    }

    async fn send_inner(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: &Bytes,
        start: Start,
        transfer: &Dispatching,
    ) -> Result<u32, BulkSendError> {
        let chunk_size: usize = (MAX_BODY_LEN_DATA as usize) - STREAM_HEADER_LEN - AEAD_TAG_LEN;
        let too_large = || BulkSendError::PayloadTooLarge { bytes: payload.len() };
        let total_bytes = u64::try_from(payload.len()).map_err(|_| too_large())?;
        let stated_chunk_size = u32::try_from(chunk_size).expect("a chunk fits MAX_BODY_LEN_DATA, a u32");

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
        // What the OPEN announces is all the receiver is told of the
        // transfer's shape; the chunk count follows from it, here as
        // there. A payload of more chunks than an index names is refused
        // before anything is sent.
        let announced = Announced::new(total_bytes, stated_chunk_size, content_hash).ok_or_else(too_large)?;
        let chunk_count = announced.chunks();
        tracing::debug!(
            stream_id, chunk_count,
            content_hash = %hex::encode(&content_hash[..8]),
            "bulk_send: sender Merkle root (computed off-tokio-thread)"
        );

        tracing::info!(stream_id, chunk_count, total_bytes = payload.len(), "bulk_send: starting");

        // ── Step 1: the transfer's first frame → control loop (sequenced) ──
        // STREAM_OPEN for a new transfer, STREAM_RESUME for one continued:
        // either states the same announcement.
        let first = match &start {
            Start::Open { clearance } => OutboundFrame::stream_open(stream_id, transfer_id, announced, *clearance),
            Start::Resume { .. } => OutboundFrame::stream_resume(stream_id, transfer_id, announced),
        };
        let (confirm_tx, confirm_rx) = oneshot::channel();
        self.command_tx.send(ControlCommand::Send { frame: first, sent: confirm_tx }).await.map_err(|e| {
            tracing::error!(stream_id, "bulk_send: the transfer's first frame not queued — the Control lane has ended: {e}");
            BulkSendError::ConnectionLost
        })?;
        tracing::debug!(stream_id, "bulk_send: first frame queued, awaiting confirmation");

        confirm_rx.await.map_err(|e| {
            tracing::error!(stream_id, "bulk_send: the control loop dropped the first frame's confirmation: {e}");
            BulkSendError::ConnectionLost
        })?;
        tracing::debug!(stream_id, "bulk_send: first frame confirmed");

        // Where the receiver holds the transfer to: nothing of a new one,
        // and for one continued, what it says. The sender asserts no
        // position of its own.
        let from = match start {
            Start::Open { .. } => 0,
            Start::Resume { answered } => {
                let answer = self.in_flight.unless_stopped(transfer, answered).await.ok_or(BulkSendError::Stopped)?;
                match answer {
                    Ok(Ok(held)) if held.chunks <= chunk_count => {
                        tracing::info!(stream_id, %transfer_id, held = held.chunks, of = chunk_count, "bulk_send: continuing");
                        held.chunks
                    }
                    Ok(Ok(held)) => {
                        // More than the transfer has: not a statement of
                        // this transfer. It is open at the receiver, and
                        // ended there.
                        tracing::error!(stream_id, %transfer_id, held = held.chunks, of = chunk_count, "bulk_send: the receiver states more than was announced");
                        self.tell(OutboundFrame::stream_reset(stream_id, transfer_id, FailureCode::FrameMalformed));
                        return Err(BulkSendError::ResumeRefused(FailureCode::FrameMalformed));
                    }
                    Ok(Err(reason)) => return Err(BulkSendError::ResumeRefused(reason)),
                    // Its registration was taken by a later transfer on
                    // the stream, or the lane ended.
                    Err(_) => return Err(BulkSendError::Stopped),
                }
            }
        };
        let already_held = usize::try_from(from).expect("a chunk index counts chunks in memory");

        // ── Step 2: Spawn rayon workers for each chunk ──────────────
        // Clone senders once before the loop — avoids per-chunk atomic
        // refcount increment (LOCK XADD on x86, LDADD on ARM) inside the
        // hot dispatch path.
        let wire_tx = self.bulk_wire_tx.clone();
        let sent_chunks = Arc::clone(&self.sent_chunks);

        for (cidx, chunk) in (from..chunk_count).zip(payload.chunks(chunk_size).skip(already_held)) {
            // Checked before the chunk takes a session_seq: every sequence
            // taken is sent, so the outbound audit chain has no gap.
            if transfer.is_stopped() {
                tracing::info!(stream_id, %transfer_id, chunk_index = cidx, "bulk_send: transfer stopped");
                return Err(BulkSendError::Stopped);
            }

            // The receiver's credit for the chunk, before anything of this
            // end's is taken for it. Given back if the transfer stops
            // before the chunk is sequenced.
            let credit = self.in_flight.unless_stopped(transfer, self.in_flight.credit(transfer)).await;
            let Some((credit_of_transfer, credit_of_session)) = credit else {
                tracing::info!(stream_id, %transfer_id, chunk_index = cidx, "bulk_send: transfer stopped awaiting credit");
                return Err(BulkSendError::Stopped);
            };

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
            // Waits while every send buffer is in use: with the workers
            // or on its way to the wire. A
            // transfer stopped meanwhile stops waiting, and no sequence is
            // taken for the chunk.
            let acquired = self
                .in_flight
                .unless_stopped(transfer, self.wire_pool.acquire(StreamSeal::wire_len(chunk.len()), self.class))
                .await;
            let Some(mut wire_buf) = acquired else {
                tracing::info!(stream_id, %transfer_id, chunk_index = cidx, "bulk_send: transfer stopped");
                return Err(BulkSendError::Stopped);
            };
            wire_buf.extend_zeroed(STREAM_HEADROOM);
            wire_buf.extend_from_slice(chunk);

            // The chunk's sequence and keys are taken here, in chunk order,
            // once nothing it needs is left to wait for but a worker; the
            // worker seals under them whatever is installed by then. From
            // here until its link is with the Data lane the sequence is in
            // the sealing pipeline: absent from the outbound audit chain,
            // and not missing.
            let sealing = self.pipeline.enter();
            let seal = self.encoder.stream_seal(stream_id, StreamKind::Payload, cidx, chunk.len());
            // Sequenced: the chunk is sent, and its credit spent.
            credit_of_transfer.spend();
            credit_of_session.spend();
            let seq = seal.session_seq;
            tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, chunk_len = chunk.len(), "bulk_send: chunk sequenced");

            self.workers.spawn(self.class, move || {
                let link_input = seal.seal(&mut wire_buf);

                // Release permit BEFORE channel sends. CPU work (seal + hash)
                // is complete. Holding the permit during try_send would block
                // new dispatches while waiting on channel capacity.
                drop(permit);

                // The sent chunk's audit link MUST be pushed before the wire
                // frame. If the queue is full (structurally
                // impossible when capacity >= inflight permits), the wire
                // frame is NOT sent — the chunk is dropped, the receiver's
                // reassembler never completes, and the outbound audit chain
                // stalls, ending the session.
                let sent = SentChunk { link: link_input, sealing };
                let audit_result = chunk_sent_chunks.try_push(seq, sent);
                if audit_result.is_err() {
                    tracing::error!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: audit link push FAILED — queue full");
                    return;
                }
                tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: audit link pushed OK");

                let wire_result = chunk_wire_tx.try_send(wire_buf);
                if wire_result.is_err() {
                    tracing::error!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: wire frame send FAILED — channel closed");
                    return;
                }
                tracing::debug!(stream_id, chunk_index = cidx, session_seq = seq, "bulk_send: wire frame sent to write task");
            });
        }

        // The transfer's last announced chunk ends it: nothing more is
        // sent of it, and the receiver answers when that chunk is in. Its
        // answer may be here already (an empty transfer is answered at its
        // OPEN) and has then stopped the transfer: a stop that finds every
        // chunk sequenced stopped nothing, and the dispatch is whole.
        tracing::debug!(stream_id, chunk_count, from, "bulk_send: every chunk dispatched");
        Ok(chunk_count - from)
    }
}

/// How a transfer's dispatch starts.
enum Start {
    /// With its STREAM_OPEN, from its first chunk.
    Open { clearance: Clearance },
    /// With a STREAM_RESUME, from where the receiver's answer says.
    Resume { answered: oneshot::Receiver<ResumeAnswer> },
}

/// A transfer whose [`BulkSender::send`] was dropped before it returned
/// (its caller's deadline passed, or the caller went away): the transfer
/// is cancelled, as [`BulkSender::cancel`] cancels it, so a send given up
/// on leaves no transfer registered and no receiver waiting for the rest.
struct Abandoned<'sender> {
    sender: &'sender BulkSender,
    stream_id: u8,
    transfer_id: uuid::Uuid,
    transfer: Dispatching,
    /// Until `send` returns.
    armed: bool,
}

impl Drop for Abandoned<'_> {
    fn drop(&mut self) {
        if self.armed {
            tracing::info!(stream_id = self.stream_id, transfer_id = %self.transfer_id, "bulk_send: send abandoned, transfer cancelled");
            self.sender.in_flight.stop_transfer(&self.transfer);
            self.sender.in_flight.end(self.stream_id, &self.transfer);
            self.sender.tell(OutboundFrame::stream_cancel(self.stream_id, self.transfer_id));
        }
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
    /// The receiver does not continue the transfer, for this reason:
    /// nothing of it was sent, and it is sent anew or not at all.
    ResumeRefused(FailureCode),
}
