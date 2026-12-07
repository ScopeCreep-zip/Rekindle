//! Inbound transfer steps shared by the STREAM handlers (OPEN, RESUME,
//! PAYLOAD, FAULT, CANCEL, RESET) and the Data lane's bulk path: open a
//! transfer, take a chunk, and after each, end the transfer once it
//! settles (`stream::inbound`), which is when the last chunk its OPEN
//! announced is in: STREAM_ACK stating the inbound audit chain and the
//! application's completion, or the application's failure and a
//! STREAM_NACK.
//!
//! Everything the application is told of an inbound transfer goes through
//! one queue, in order ([`BulkDataSignal`]): its chunks in index order,
//! then its one end. Nothing here calls the application directly: an end
//! told ahead of the queue would reach it before the chunks still queued.
//! Queueing never waits: what the queue holds is bounded by the credit
//! the sender was granted (`stream::flow_control`).
//!
//! A chunk the transfer refuses is answered here, once for every path: a
//! duplicate is dropped (the sender sent it twice; the transfer is intact);
//! any other refusal (beyond the window or the transfer's credit, too many
//! chunks ahead of the OPEN, not what the OPEN announced) means the
//! transfer cannot complete, so it ends as failed and the sender is told
//! with a STREAM_NACK. A chunk
//! beyond the session's credit ends the session.
//!
//! A transfer interrupted through no fault of its own (its sender stops,
//! or the session ends) is suspended, not ended, when the session
//! negotiated RESUME (`stream::resume`): the application is told
//! `Suspended` after the chunks it was given, and the transfer's end
//! comes later, once: completed or failed after its sender continues it,
//! or failed when it is forgotten or its time passes.

use std::collections::HashMap;
use std::sync::Arc;

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::v4::wire::constants::{carries_a_body, MAX_MESSAGE_LEN};
use crate::v4::audit::chain::Statement;
use crate::v4::clock::Instant;
use crate::v4::codec::stream::ack as ack_codec;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::bulk::pool::PlaintextBuf;
use crate::v4::router::{ConnectionInfo, FrameRouter, Refused};
use crate::v4::stream::flow_control::HeldBuf;
use crate::v4::stream::inbound::{Announced, Closed, InboundTransfers, Settlement};
use crate::v4::stream::reassembler::{ChunkRefused, Progress};
use crate::v4::stream::resume::{Held, Session, Suspended};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// Why a suspended transfer nobody continued ends.
const NOT_CONTINUED: &str = "not continued within its time";

/// What a session keeps the transfers interrupted on it in, and as whose.
#[derive(Clone, Copy)]
pub struct Keeping<'a> {
    pub suspended: &'a Suspended,
    pub session: Session,
    /// Whether the session negotiated RESUME: without it nothing is kept
    /// and nothing is continued.
    pub negotiated: bool,
}

/// The bytes of message bodies a session holds at once, received or
/// announced: two of the largest. A body is held only from its transfer's
/// OPEN until the datagram that names it, which its sender sends as soon
/// as the transfer is acknowledged; a peer that sends bodies and names
/// none has its next one refused at its OPEN.
const HELD_BODIES_BYTES: u64 = 2 * MAX_MESSAGE_LEN as u64;

/// A message body on its way to the datagram that names it.
struct HeldBody {
    /// What its transfer's OPEN announced: its share of the budget.
    announced: u64,
    content: Bytes,
    /// Whether the transfer completed: the content is all of it, proved
    /// against the digest its OPEN stated.
    whole: bool,
}

#[derive(Default)]
struct HeldBodies {
    by_transfer: HashMap<uuid::Uuid, HeldBody>,
    bytes: u64,
}

/// The message bodies a session holds: the payloads of requests,
/// notifications and replies too large for a Control frame, each received
/// as a transfer on a body stream (`wire::constants::carries_a_body`) and
/// kept until the datagram that names it arrives
/// (`codec::datagram::Body::Transfer`). The Data lane fills it, the
/// Control lane's datagram handlers take from it: a handle, shared by the
/// two.
#[derive(Clone, Default)]
pub struct Bodies(Arc<Mutex<HeldBodies>>);

impl Bodies {
    /// Make room for the body `transfer_id`, announced as `announced`
    /// bytes. Whether there was room: the budget is charged what is
    /// announced, before a byte of it arrives.
    fn admit(&self, transfer_id: uuid::Uuid, announced: u64) -> bool {
        let mut held = self.0.lock();
        if held.bytes.saturating_add(announced) > HELD_BODIES_BYTES || held.by_transfer.contains_key(&transfer_id) {
            return false;
        }
        held.bytes += announced;
        held.by_transfer.insert(transfer_id, HeldBody { announced, content: Bytes::new(), whole: false });
        true
    }

    /// The one chunk of the body `transfer_id`: copied out of the buffer
    /// it arrived in, which goes back to its pool, into one that is
    /// scrubbed when the application lets go of the payload.
    fn hold(&self, transfer_id: uuid::Uuid, chunk: &[u8]) {
        if let Some(body) = self.0.lock().by_transfer.get_mut(&transfer_id) {
            body.content = Bytes::from_owner(zeroize::Zeroizing::new(chunk.to_vec()));
        }
    }

    /// The transfer of the body `transfer_id` completed.
    fn whole(&self, transfer_id: uuid::Uuid) {
        if let Some(body) = self.0.lock().by_transfer.get_mut(&transfer_id) {
            body.whole = true;
        }
    }

    /// Hold the body `transfer_id` no longer: its transfer failed, its
    /// sender ended it, or the datagram that named it was not delivered.
    /// Whether one was held.
    pub fn forget(&self, transfer_id: uuid::Uuid) -> bool {
        let mut held = self.0.lock();
        let Some(body) = held.by_transfer.remove(&transfer_id) else { return false };
        held.bytes -= body.announced;
        true
    }

    /// The body `transfer_id`, whole, for the datagram that names it: it
    /// is held no longer. `None` for one not held, or not yet whole (an
    /// honest sender names a body only once its transfer is
    /// acknowledged), which stays as it is.
    #[must_use]
    pub fn take(&self, transfer_id: uuid::Uuid) -> Option<Bytes> {
        let mut held = self.0.lock();
        if !held.by_transfer.get(&transfer_id)?.whole {
            return None;
        }
        let body = held.by_transfer.remove(&transfer_id)?;
        held.bytes -= body.announced;
        Some(body.content)
    }

    /// The payload of a datagram whose plaintext is `frame` and whose
    /// codec read `body` from it: a view of the frame, or the body the
    /// frame names.
    ///
    /// # Errors
    ///
    /// `Refused(TransferIdUnknown)` for a frame naming a body this end
    /// does not hold whole.
    pub fn payload(&self, frame: &Bytes, body: crate::v4::codec::datagram::Body<'_>) -> Result<Bytes, HandlerError> {
        use crate::v4::codec::datagram::Body;
        match body {
            Body::Inline(bytes) => Ok(frame.slice_ref(bytes)),
            Body::Transfer(transfer_id) => self.take(transfer_id).ok_or(HandlerError::Refused(FailureCode::TransferIdUnknown)),
        }
    }

    /// What an inbound transfer on a body stream tells: never the
    /// application's.
    fn told(&self, signal: BulkDataSignal) {
        match signal {
            BulkDataSignal::Chunk { transfer_id, data, .. } => self.hold(transfer_id, &data),
            BulkDataSignal::Complete { transfer_id, .. } => self.whole(transfer_id),
            BulkDataSignal::Failed { transfer_id, .. } | BulkDataSignal::Suspended { transfer_id, .. } => {
                self.forget(transfer_id);
            }
        }
    }
}

#[cfg(test)]
impl Bodies {
    /// Hold `content` as the body `transfer_id`, whole: what its
    /// transfer's OPEN, chunk and completion leave, for a test of what
    /// takes it.
    pub(crate) fn held_whole_for_test(&self, transfer_id: uuid::Uuid, content: &[u8]) {
        let announced = u64::try_from(content.len()).expect("a test's body is counted by a u64");
        assert!(self.admit(transfer_id, announced), "room for the body");
        self.hold(transfer_id, content);
        self.whole(transfer_id);
    }
}

/// The stream a signal is of.
fn stream_of(signal: &BulkDataSignal) -> u8 {
    match signal {
        BulkDataSignal::Chunk { stream_id, .. }
        | BulkDataSignal::Complete { stream_id, .. }
        | BulkDataSignal::Failed { stream_id, .. }
        | BulkDataSignal::Suspended { stream_id, .. } => *stream_id,
    }
}

/// Tell of an inbound transfer's step: to the session's held bodies when
/// its stream carries one, and otherwise queued on the application's bulk
/// channel. With the application's end of the channel gone the signal is
/// dropped here.
fn tell(bulk: &mpsc::UnboundedSender<BulkDataSignal>, bodies: &Bodies, signal: BulkDataSignal) {
    if carries_a_body(stream_of(&signal)) {
        bodies.told(signal);
    } else if bulk.send(signal).is_err() {
        tracing::debug!("inbound transfer: the application's bulk channel is closed");
    }
}

/// What each chunk of the transfer `carried` on `stream_id` is given to as
/// it becomes deliverable: the one place a chunk becomes the
/// application's (or a held body), queued as it is delivered and collected
/// nowhere.
fn delivery<'a>(
    bulk: &'a mpsc::UnboundedSender<BulkDataSignal>,
    bodies: &'a Bodies,
    stream_id: u8,
    carried: Option<(uuid::Uuid, Announced)>,
) -> impl FnMut(u32, HeldBuf) + 'a {
    move |chunk_index, data| {
        let (transfer_id, announced) = carried.expect("a chunk is delivered by the transfer open on its stream");
        tell(bulk, bodies, BulkDataSignal::Chunk { stream_id, transfer_id, chunk_index, announced_bytes: announced.total_bytes(), data });
    }
}

/// What the inbound transfer steps act on.
pub struct Inbound<'a> {
    pub transfers: &'a mut InboundTransfers,
    /// The application's bulk channel: chunks in index order per stream,
    /// then each transfer's one end. A signal sent after the application
    /// has dropped its end of the channel is dropped, which releases what
    /// it held; the Data lane ends on finding the channel closed.
    pub bulk: &'a mpsc::UnboundedSender<BulkDataSignal>,
    pub outbound: &'a mut Vec<OutboundFrame>,
    /// What this end states of its inbound audit chain now: a STREAM_ACK
    /// carries it, for the sender to compare with its outbound chain.
    pub chain: Statement,
    pub keeping: Keeping<'a>,
    /// The session's held message bodies: what a transfer on a body
    /// stream delivers to, in place of the application.
    pub bodies: &'a Bodies,
}

impl Inbound<'_> {
    /// Open `transfer_id` on `stream_id`, continuing from `from`, by the
    /// OPEN or RESUME sent at `session_seq`, held to what its OPEN
    /// `announced` of it. A transfer that announced no chunk is complete
    /// here.
    ///
    /// # Errors
    ///
    /// `StreamAlreadyOpen` when an inbound transfer is open on the stream;
    /// `StreamIdExhausted` when as many as the session takes are open or
    /// ended with the application yet to take their ends. On a body
    /// stream: `Refused(FrameTooLarge)` for a transfer of more than one
    /// chunk, which no message is, and `Refused(BackpressureExhausted)`
    /// when the session holds as many bytes of bodies as it holds.
    pub fn begin(
        &mut self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        from: Progress,
        announced: Announced,
        session_seq: u64,
    ) -> Result<(), HandlerError> {
        self.has_room(stream_id)?;
        if carries_a_body(stream_id) {
            if announced.chunks() > 1 || announced.total_bytes() > u64::from(MAX_MESSAGE_LEN) {
                return Err(HandlerError::Refused(FailureCode::FrameTooLarge));
            }
            if !self.bodies.admit(transfer_id, announced.total_bytes()) {
                return Err(HandlerError::Refused(FailureCode::BackpressureExhausted));
            }
        }
        let Self { transfers, bulk, bodies, .. } = self;
        let deliver = delivery(bulk, bodies, stream_id, Some((transfer_id, announced)));
        if let Err(refused) = transfers.open(stream_id, transfer_id, from, announced, session_seq, deliver) {
            // Not opened: a body admitted for it is held no longer,
            // whether or not the refusal finds a transfer to fail.
            self.bodies.forget(transfer_id);
            return self.refuse(stream_id, refused);
        }
        self.progress(stream_id);
        Ok(())
    }

    /// Whether a transfer can be opened on `stream_id` now.
    ///
    /// # Errors
    ///
    /// `StreamAlreadyOpen`, `StreamIdExhausted` ([`Self::begin`]).
    fn has_room(&self, stream_id: u8) -> Result<(), HandlerError> {
        if self.transfers.is_open(stream_id) {
            return Err(HandlerError::StreamAlreadyOpen(stream_id));
        }
        if self.transfers.is_full() {
            return Err(HandlerError::StreamIdExhausted);
        }
        Ok(())
    }

    /// Take an inline chunk (STREAM_PAYLOAD, STREAM_FAULT) sent at
    /// `session_seq`: the same path as a bulk chunk, its digest taken here.
    ///
    /// # Errors
    ///
    /// `FlowControlViolated`, which ends the session, for a chunk beyond
    /// the session's credit.
    pub fn chunk(&mut self, stream_id: u8, chunk_index: u32, data: PlaintextBuf, session_seq: u64) -> Result<(), HandlerError> {
        let digest = *blake3::hash(&data).as_bytes();
        self.bulk_chunk(stream_id, chunk_index, data, digest, session_seq)
    }

    /// Take a chunk sent at `session_seq`. With no transfer open on its
    /// stream it is held: it overtook its OPEN, or it is a late chunk of an
    /// ended transfer, which the next OPEN's fence drops.
    ///
    /// # Errors
    ///
    /// `FlowControlViolated`, which ends the session, for a chunk beyond
    /// the session's credit.
    pub fn bulk_chunk(
        &mut self,
        stream_id: u8,
        chunk_index: u32,
        data: PlaintextBuf,
        digest: [u8; 32],
        session_seq: u64,
    ) -> Result<(), HandlerError> {
        let Self { transfers, bulk, bodies, .. } = self;
        // With no transfer open on the stream the chunk is set aside and
        // nothing is delivered.
        let deliver = delivery(bulk, bodies, stream_id, transfers.carried(stream_id));
        if let Err(refused) = transfers.insert(stream_id, chunk_index, data, digest, session_seq, deliver) {
            return self.refuse(stream_id, refused);
        }
        self.progress(stream_id);
        Ok(())
    }

    /// The sender stopped sending `transfer_id` on `stream_id`
    /// (STREAM_CANCEL) at `now`. The transfer is suspended when the
    /// session keeps interrupted transfers and has room for it, and ends
    /// as failed otherwise; either way the sender is told what is held of
    /// it and for how long (STREAM_HELD). A cancel naming a transfer that
    /// is not the one open on the stream is of one that ended or was
    /// suspended before: nothing changes, and the answer states what is
    /// kept of it.
    pub fn cancelled(&mut self, stream_id: u8, transfer_id: uuid::Uuid, now: Instant) {
        let held = if self.is_carrying(stream_id, transfer_id) {
            let closed = self.transfers.close(stream_id).expect("the transfer the stream carries");
            tracing::info!(stream_id, %transfer_id, "inbound transfer: cancelled by its sender");
            self.interrupted(stream_id, closed, "cancelled by the sender", now)
        } else {
            self.keeping.suspended.stated(self.keeping.session.peer, transfer_id, now).unwrap_or(Held::NOTHING)
        };
        self.outbound.push(OutboundFrame::stream_held(stream_id, transfer_id, held));
    }

    /// The sender ended `transfer_id` for good (STREAM_RESET): open on
    /// `stream_id`, it ends as failed; suspended, it is forgotten, and
    /// ends as failed for the application of the session that suspended
    /// it when that is this one. A reset naming neither is of a transfer
    /// that already ended, and is dropped.
    pub fn reset(&mut self, stream_id: u8, transfer_id: uuid::Uuid) {
        const REASON: &str = "reset by the sender";
        if self.is_carrying(stream_id, transfer_id) {
            self.transfers.close(stream_id);
            tracing::info!(stream_id, %transfer_id, "inbound transfer: reset by its sender");
            self.fail(stream_id, transfer_id, REASON);
        } else if self.bodies.forget(transfer_id) {
            // A body whose datagram its sender did not send after all.
            tracing::debug!(stream_id, %transfer_id, "inbound transfer: a held message body its sender ended");
        } else if !self.forgotten(transfer_id, REASON) {
            tracing::debug!(stream_id, %transfer_id, "STREAM_RESET for no transfer open or kept: dropped");
        }
    }

    /// The sender continues `transfer_id` on `stream_id` (the
    /// STREAM_RESUME sent at `session_seq`), restating what its OPEN
    /// `announced`, at `now`. A transfer this session suspended goes on
    /// from where it stopped. One an earlier session suspended is put to
    /// the application first (`FrameRouter::on_bulk_resume`), which alone
    /// knows whether it still holds what that session gave it. Taken, the
    /// sender is told where to continue (STREAM_HELD) and the transfer is
    /// open; otherwise it is told why not (STREAM_RESUME_DENY), which is
    /// the one answer.
    ///
    /// # Errors
    ///
    /// What opening the transfer gives ([`Self::begin`]) when one of its
    /// early chunks is refused.
    pub fn resume(
        &mut self,
        router: &dyn FrameRouter,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        announced: Announced,
        session_seq: u64,
        now: Instant,
    ) -> Result<(), HandlerError> {
        let Keeping { suspended, session, negotiated } = self.keeping;
        let deny = |reason: FailureCode| OutboundFrame::stream_resume_deny(stream_id, transfer_id, reason);
        if !negotiated {
            self.outbound.push(deny(FailureCode::CapabilityMismatch));
            return Ok(());
        }
        if let Err(no_room) = self.has_room(stream_id) {
            self.outbound.push(deny(no_room.failure_code()));
            return Ok(());
        }
        let (held, suspended_in) = match suspended.held(session, transfer_id, announced, now) {
            Ok(kept) => kept,
            Err(not_resumed) => {
                tracing::info!(stream_id, %transfer_id, ?not_resumed, "inbound transfer: resume refused");
                self.outbound.push(deny(not_resumed.failure_code()));
                return Ok(());
            }
        };
        if suspended_in != session.id {
            if let Err(Refused(reason)) = router.on_bulk_resume(info, stream_id, transfer_id, held) {
                tracing::info!(stream_id, %transfer_id, ?reason, "inbound transfer: the application does not continue it");
                // What the application no longer holds is not kept for it.
                suspended.forget(session.peer, transfer_id);
                self.outbound.push(deny(reason));
                return Ok(());
            }
        }
        let resumed = suspended.resume(session.peer, transfer_id).expect("kept: found under this lane's own hold a moment ago");
        tracing::info!(stream_id, %transfer_id, chunks = held.chunks, "inbound transfer: continued");
        // Told before whatever opening it owes: a transfer with nothing
        // left to send completes as it opens.
        self.outbound.push(OutboundFrame::stream_held(stream_id, transfer_id, held));
        self.begin(stream_id, transfer_id, resumed.from, resumed.announced, session_seq)
    }

    /// The application abandons the inbound transfer on `stream_id`: it ends
    /// as failed, its held chunks are dropped, and the sender is told
    /// (STREAM_NACK, `ReceiverAbandoned`). Nothing to do when no transfer is
    /// open on the stream.
    pub fn abandon(&mut self, stream_id: u8) {
        const REASON: &str = "abandoned by the receiver";
        let Some(closed) = self.transfers.close(stream_id) else {
            return;
        };
        tracing::info!(stream_id, transfer_id = %closed.transfer_id, "inbound transfer: abandoned by the application");
        self.fail(stream_id, closed.transfer_id, REASON);
        self.nack(stream_id, Some(closed.transfer_id), 0, FailureCode::ReceiverAbandoned, REASON);
    }

    /// The application forgets the suspended transfer `transfer_id`: it
    /// cannot be continued, and ends as failed. Its sender is told when it
    /// next tries to continue it.
    pub fn forget(&mut self, transfer_id: uuid::Uuid) {
        self.forgotten(transfer_id, "forgotten by the receiver");
    }

    /// End, as failed, every transfer this session suspended that is past
    /// its time at `now`.
    pub fn expire(&mut self, now: Instant) {
        for ended in self.keeping.suspended.expired_of(self.keeping.session, now) {
            tracing::info!(stream_id = ended.stream_id, transfer_id = %ended.transfer_id, "inbound transfer: suspended past its time");
            self.fail(ended.stream_id, ended.transfer_id, NOT_CONTINUED);
        }
    }

    /// When the first of the transfers this session suspended passes its
    /// time.
    #[must_use]
    pub fn next_expiry(&self) -> Option<Instant> {
        self.keeping.suspended.next_expiry_of(self.keeping.session)
    }

    /// The session has ended, at `now`: every inbound transfer still open
    /// is suspended for a later session to continue, or ends as failed
    /// when it is not kept; the application is told after whatever of the
    /// transfer is queued. Nothing is sent: there is no peer to tell.
    pub fn session_ended(&mut self, now: Instant) {
        for (stream_id, closed) in self.transfers.close_all() {
            tracing::info!(stream_id, transfer_id = %closed.transfer_id, "inbound transfer: interrupted by its session's end");
            self.interrupted(stream_id, closed, "the session ended", now);
        }
    }

    /// Whether `transfer_id` is the transfer open on `stream_id`.
    fn is_carrying(&self, stream_id: u8, transfer_id: uuid::Uuid) -> bool {
        self.transfers.carried(stream_id).is_some_and(|(carried, _)| carried == transfer_id)
    }

    /// `closed`, no longer open on `stream_id`, was interrupted at `now`
    /// through no fault of its own: suspended when the session keeps such
    /// transfers and has room, failed for `reason` otherwise. What is held
    /// of it, kept or not.
    fn interrupted(&mut self, stream_id: u8, closed: Closed, reason: &'static str, now: Instant) -> Held {
        let Keeping { suspended, session, negotiated } = self.keeping;
        let transfer_id = closed.transfer_id;
        let unkept = Held {
            chunks: u32::try_from(closed.progress.next_chunk).expect("a transfer's chunks are counted by a u32"),
            bytes: closed.progress.bytes,
            kept_for_ms: 0,
        };
        // A message body is not kept for a later session: its message is
        // sent again whole, by whoever still wants it sent.
        let kept = if negotiated && !carries_a_body(stream_id) { suspended.suspend(session, stream_id, closed, now) } else { None };
        if let Some(held) = kept {
            self.tell(BulkDataSignal::Suspended { stream_id, transfer_id, held });
            held
        } else {
            self.fail(stream_id, transfer_id, reason);
            unkept
        }
    }

    /// Forget the suspended transfer `transfer_id` of this session's peer,
    /// failing it for `reason` when this session suspended it. Whether
    /// one was kept.
    fn forgotten(&mut self, transfer_id: uuid::Uuid, reason: &'static str) -> bool {
        let Keeping { suspended, session, .. } = self.keeping;
        let Some(ended) = suspended.forget(session.peer, transfer_id) else {
            return false;
        };
        tracing::info!(%transfer_id, reason, "inbound transfer: suspended and now forgotten");
        // Another session's application was told its suspension when
        // that session ended, and is not here to be told more.
        if ended.session == session.id {
            self.fail(ended.stream_id, transfer_id, reason);
        }
        true
    }

    /// Tell of a transfer's step: the application, or the held bodies.
    fn tell(&self, signal: BulkDataSignal) {
        tell(self.bulk, self.bodies, signal);
    }

    /// End `transfer_id` as failed for the application: its end, after
    /// whatever of it is queued.
    fn fail(&mut self, stream_id: u8, transfer_id: uuid::Uuid, reason: &'static str) {
        self.tell(BulkDataSignal::Failed { stream_id, transfer_id, reason, end: self.transfers.end() });
    }

    /// Answer a chunk the transfer refused.
    ///
    /// # Errors
    ///
    /// `FlowControlViolated`, which ends the session, for a chunk beyond
    /// the session's credit.
    fn refuse(&mut self, stream_id: u8, refused: ChunkRefused) -> Result<(), HandlerError> {
        let code = match refused {
            ChunkRefused::SessionOverrun { limit, .. } => {
                tracing::error!(stream_id, ?refused, "inbound transfer: chunk beyond the session's credit");
                return Err(HandlerError::FlowControlViolated { limit });
            }
            ChunkRefused::Duplicate { chunk_index } => {
                tracing::debug!(stream_id, chunk_index, "inbound transfer: duplicate chunk dropped");
                return Ok(());
            }
            ChunkRefused::Stale { chunk_index } => {
                tracing::debug!(stream_id, chunk_index, "inbound transfer: chunk of an earlier transfer dropped");
                return Ok(());
            }
            // The sender ran past the receiver's window, its credit, or the
            // OPEN it owes.
            ChunkRefused::OutsideWindow { .. } | ChunkRefused::EarlyOverflow { .. } | ChunkRefused::BeyondCredit { .. } => {
                FailureCode::BackpressureExhausted
            }
            // The sender broke what its OPEN announced of the transfer.
            ChunkRefused::BeyondEnd { .. } | ChunkRefused::WrongLength { .. } => FailureCode::FrameMalformed,
        };
        let chunk_index = refused.chunk_index();
        tracing::warn!(stream_id, ?refused, "inbound transfer: chunk refused, transfer failed");
        // The transfer the chunk failed; none when its stream has none
        // open (more chunks ahead of an OPEN than are held).
        let failed = self.transfers.close(stream_id).map(|closed| closed.transfer_id);
        if let Some(transfer_id) = failed {
            self.fail(stream_id, transfer_id, "chunk refused");
        }
        self.nack(stream_id, failed, chunk_index, code, &format!("{refused:?}"));
        Ok(())
    }

    /// Tell the sender its transfer `transfer_id` on `stream_id` is
    /// refused.
    fn nack(&mut self, stream_id: u8, transfer_id: Option<uuid::Uuid>, chunk_index: u32, reason_code: FailureCode, detail: &str) {
        self.outbound.push(OutboundFrame::stream_nack(stream_id, transfer_id, chunk_index, reason_code, detail));
    }

    /// End the transfer if it has settled.
    fn progress(&mut self, stream_id: u8) {
        match self.transfers.settle(stream_id) {
            None => {}
            Some(Settlement::Completed { transfer_id, total_bytes, total_chunks }) => {
                tracing::debug!(stream_id, %transfer_id, total_bytes, total_chunks, "inbound transfer: complete");
                let ack = ack_codec::StreamAckPayload {
                    transfer_id,
                    ack_byte_count: total_bytes,
                    ack_chunk_count: total_chunks,
                    audit: self.chain,
                };
                self.outbound.push(OutboundFrame::Data {
                    stream_id,
                    kind: StreamKind::Ack,
                    chunk_index: total_chunks,
                    payload: Payload::write(|buf| ack_codec::encode(&ack, buf)),
                });
                self.tell(BulkDataSignal::Complete { stream_id, transfer_id, total_bytes, total_chunks, end: self.transfers.end() });
            }
            Some(Settlement::Failed { transfer_id, reason }) => {
                tracing::error!(stream_id, %transfer_id, reason, "inbound transfer: failed");
                self.fail(stream_id, transfer_id, reason);
                self.nack(stream_id, Some(transfer_id), 0, FailureCode::ContentHashMismatch, reason);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::codec::datagram::Body;

    fn id(n: u128) -> uuid::Uuid {
        uuid::Uuid::from_u128(n)
    }

    #[test]
    fn a_body_is_taken_once_and_only_when_its_transfer_is_whole() {
        let bodies = Bodies::default();
        assert!(bodies.admit(id(1), 5));
        bodies.hold(id(1), b"asked");
        assert_eq!(bodies.take(id(1)), None, "its transfer has not completed: it may yet fail");
        bodies.whole(id(1));
        assert_eq!(bodies.take(id(1)).as_deref(), Some(&b"asked"[..]));
        assert_eq!(bodies.take(id(1)), None, "taken once");
        assert_eq!(bodies.take(id(2)), None, "never held");
    }

    #[test]
    fn a_datagrams_payload_is_its_own_bytes_or_the_body_it_names() {
        let bodies = Bodies::default();
        let frame = Bytes::from_static(b"head|within");
        assert_eq!(bodies.payload(&frame, Body::Inline(&frame[5..])).unwrap(), &b"within"[..]);

        bodies.admit(id(1), 5);
        bodies.hold(id(1), b"ahead");
        bodies.whole(id(1));
        assert_eq!(bodies.payload(&frame, Body::Transfer(id(1))).unwrap(), &b"ahead"[..]);
        let not_held = bodies.payload(&frame, Body::Transfer(id(1)));
        assert!(matches!(not_held, Err(HandlerError::Refused(FailureCode::TransferIdUnknown))), "{not_held:?}");
    }

    #[test]
    fn bodies_are_held_to_a_budget_of_bytes_charged_as_they_are_announced() {
        let bodies = Bodies::default();
        let largest = u64::from(MAX_MESSAGE_LEN);
        assert!(bodies.admit(id(1), largest));
        assert!(bodies.admit(id(2), largest));
        assert!(!bodies.admit(id(3), 1), "two of the largest are held, with nothing of either received");
        assert!(!bodies.admit(id(1), 0), "a transfer is one body");

        // Each way a body stops being held gives its bytes back.
        assert!(bodies.forget(id(1)));
        assert!(!bodies.forget(id(1)));
        assert!(bodies.admit(id(3), largest));
        bodies.whole(id(2));
        assert!(bodies.take(id(2)).is_some());
        assert!(bodies.admit(id(4), largest));
    }

    #[test]
    fn a_body_streams_transfer_is_told_to_the_held_bodies_and_never_to_the_application() {
        use crate::v4::bulk::pool::PlaintextBuf;
        use crate::v4::stream::flow_control::{Held, Released};
        use crate::v4::wire::constants::FIRST_BODY_STREAM;

        let (bulk, mut application) = mpsc::unbounded_channel();
        let bodies = Bodies::default();
        let released = Released::new();
        let of_transfer = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let chunk = |stream_id, transfer_id| BulkDataSignal::Chunk {
            stream_id,
            transfer_id,
            chunk_index: 0,
            announced_bytes: 4,
            data: HeldBuf::new(PlaintextBuf::Owned(Bytes::from_static(b"body")), Held::new(&released, &of_transfer)),
        };

        bodies.admit(id(1), 4);
        tell(&bulk, &bodies, chunk(FIRST_BODY_STREAM, id(1)));
        assert_eq!(released.chunks(), 1, "copied out: its buffer and its credit are let go at once");
        tell(&bulk, &bodies, BulkDataSignal::Complete { stream_id: FIRST_BODY_STREAM, transfer_id: id(1), total_bytes: 4, total_chunks: 1, end: released.end() });
        assert_eq!(released.ends_untaken(), 0, "no end waits on an application that is never told it");
        assert!(application.try_recv().is_err());
        assert_eq!(bodies.take(id(1)).as_deref(), Some(&b"body"[..]));

        // A body whose transfer fails is held no longer.
        bodies.admit(id(2), 4);
        tell(&bulk, &bodies, BulkDataSignal::Failed { stream_id: FIRST_BODY_STREAM, transfer_id: id(2), reason: "chunk refused", end: released.end() });
        assert!(!bodies.forget(id(2)));

        // Any other stream's transfer is the application's.
        tell(&bulk, &bodies, chunk(FIRST_BODY_STREAM - 1, id(3)));
        assert!(matches!(application.try_recv(), Ok(BulkDataSignal::Chunk { transfer_id, .. }) if transfer_id == id(3)));
    }
}
