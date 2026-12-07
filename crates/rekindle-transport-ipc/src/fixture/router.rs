//! The routers tests and benches stand in for an application with:
//! [`MockRouter`] records every delivery and answers each request with its
//! own payload; [`ReplyRouter`] is one connection's router recording into
//! a `MockRouter` its server's connections share.

use std::sync::Arc;

use bytes::Bytes;
use parking_lot::Mutex;

use crate::v4::router::{Answer, ConnectionInfo, ConnectionPhase, Delivery, FrameRouter, NotAnswered, Refused, Request};
use crate::v4::stream::flow_control::HeldBuf;
use crate::v4::stream::resume::Held;
use crate::v4::streaming::dmabuf::DmaBufRef;
use crate::v4::streaming::{SharedMemRef, SlotData};
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::SendFrameError;

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub info: ConnectionInfo,
    pub message_id: uuid::Uuid,
    pub sender_clearance: Clearance,
    pub payload: Bytes,
    pub reply_within: std::time::Duration,
}

#[derive(Debug, Clone)]
pub struct CapturedNotify {
    pub info: ConnectionInfo,
    pub message_id: uuid::Uuid,
    pub sender_clearance: Clearance,
    pub payload: Bytes,
}

#[derive(Debug, Clone)]
pub struct CapturedPublish {
    pub info: ConnectionInfo,
    pub topic_hash: [u8; 32],
    pub event_seq: u32,
    pub sender_clearance: Clearance,
    pub payload: Bytes,
}

#[derive(Debug, Clone)]
pub struct CapturedReply {
    pub info: ConnectionInfo,
    pub message_id: uuid::Uuid,
    pub correlation_id: uuid::Uuid,
    pub status_phase: u32,
    pub payload: Bytes,
}

#[derive(Debug, Clone)]
pub struct CapturedReject {
    pub info: ConnectionInfo,
    pub rejected_message_id: uuid::Uuid,
    pub reason_code: FailureCode,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkComplete {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
    pub total_bytes: u64,
    pub total_chunks: u32,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkFailed {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkRefused {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    /// The transfer the refusal names.
    pub transfer_id: Option<uuid::Uuid>,
    pub reason_code: FailureCode,
    pub chunk_index: u32,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkReference {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
    pub content_hash: [u8; 32],
    pub total_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkChunk {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
    pub chunk_index: u32,
    pub data: Vec<u8>,
}

/// What an end holds of a transfer, as a router was told: a suspension of
/// an inbound one, a resume put to the application, or the peer's
/// statement of an outbound one.
#[derive(Debug, Clone)]
pub struct CapturedHeld {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub transfer_id: uuid::Uuid,
    pub held: Held,
}

#[derive(Debug, Clone)]
pub struct CapturedAck {
    pub info: ConnectionInfo,
    pub message_ids: Vec<uuid::Uuid>,
}

#[derive(Debug, Clone)]
pub struct CapturedStateChange {
    pub info: ConnectionInfo,
    pub old_phase: ConnectionPhase,
    pub new_phase: ConnectionPhase,
}

#[derive(Debug, Clone)]
pub struct CapturedArenaWrite {
    pub info: ConnectionInfo,
    pub shmref: SharedMemRef,
    pub data: Vec<u8>,
}

/// A DMA-BUF as delivered: its description and the descriptors that came
/// with it, which the record owns.
#[derive(Debug)]
pub struct CapturedDmaBufRef {
    pub info: ConnectionInfo,
    pub dmabuf: DmaBufRef,
    pub buffer: std::os::unix::io::OwnedFd,
    pub fence: Option<std::os::unix::io::OwnedFd>,
}

/// Holds whoever passes it until it is opened.
#[derive(Default)]
struct Gate {
    open: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
}

/// A recording application held inside its deliveries of bulk chunks
/// ([`MockRouter::hold_bulk_chunks`]), as a slow one would be, until this
/// is dropped: by the test that lets it out, or by a test that fails while
/// it is held, which then ends as failed and does not wait on a delivery
/// nobody will let out.
#[must_use = "the application is let out of its deliveries when this is dropped"]
pub struct HeldDeliveries {
    router: Arc<MockRouter>,
    gate: Arc<Gate>,
}

impl Drop for HeldDeliveries {
    fn drop(&mut self) {
        *self.router.bulk_chunk_gate.lock() = None;
        self.gate.open();
    }
}

impl Gate {
    /// Let everyone held, and everyone after, through.
    fn open(&self) {
        *self.open.lock().expect("a gate's lock is not poisoned") = true;
        self.opened.notify_all();
    }

    fn pass(&self) {
        let mut open = self.open.lock().expect("a gate's lock is not poisoned");
        while !*open {
            open = self.opened.wait(open).expect("a gate's lock is not poisoned");
        }
    }
}

/// Records every delivery for assertion in tests.
#[derive(Default)]
pub struct MockRouter {
    /// When set, every bulk chunk's delivery is held at this gate after it
    /// is recorded ([`Self::hold_bulk_chunks`]).
    bulk_chunk_gate: Mutex<Option<Arc<Gate>>>,
    /// When set, requests, notifications and publishes are refused with
    /// this code and not recorded: an application that does not take them.
    pub refuse_deliveries: Mutex<Option<FailureCode>>,
    /// When set, each request is taken and then rejected with this code
    /// (`Answer::reject`) in place of answered: an application that will
    /// not answer what it took.
    pub reject_requests: Mutex<Option<FailureCode>>,
    /// When set, each request is taken and its answer kept in
    /// `unanswered`: an application that has not answered yet.
    pub leave_requests_unanswered: Mutex<bool>,
    /// The answers of the requests left unanswered, in the order they
    /// were taken: a test answers through one, or lets go of it.
    pub unanswered: Mutex<Vec<Answer>>,
    pub requests: Mutex<Vec<CapturedRequest>>,
    pub notifications: Mutex<Vec<CapturedNotify>>,
    pub publishes: Mutex<Vec<CapturedPublish>>,
    /// Subscriptions of this end's the peer registered, with their topics.
    pub subscribed: Mutex<Vec<(uuid::Uuid, Vec<[u8; 32]>)>>,
    /// Subscriptions of this end's the peer refused, with its reason.
    pub subscriptions_refused: Mutex<Vec<(uuid::Uuid, FailureCode)>>,
    /// Subscriptions of this end's the peer answered an UNSUBSCRIBE of.
    pub unsubscribed: Mutex<Vec<uuid::Uuid>>,
    pub replies: Mutex<Vec<CapturedReply>>,
    pub rejects: Mutex<Vec<CapturedReject>>,
    /// Inbound transfers completed.
    pub bulk_completes: Mutex<Vec<CapturedBulkComplete>>,
    /// Inbound transfers failed.
    pub bulk_failures: Mutex<Vec<CapturedBulkFailed>>,
    /// Outbound transfers acknowledged.
    pub bulk_acknowledgements: Mutex<Vec<CapturedBulkComplete>>,
    /// Outbound transfers refused.
    pub bulk_refusals: Mutex<Vec<CapturedBulkRefused>>,
    pub bulk_chunks: Mutex<Vec<CapturedBulkChunk>>,
    /// Inbound transfers suspended.
    pub bulk_suspensions: Mutex<Vec<CapturedHeld>>,
    /// Resumes of transfers an earlier session suspended, each put to this
    /// application, continued or not.
    pub bulk_resumes: Mutex<Vec<CapturedHeld>>,
    /// When set, such a resume is refused with this code: an application
    /// that no longer holds what the earlier session gave it.
    pub refuse_resumes: Mutex<Option<FailureCode>>,
    /// What the peer stated it holds of outbound transfers this end
    /// stopped.
    pub bulk_held: Mutex<Vec<CapturedHeld>>,
    /// The content this application holds, by address: a reference to any
    /// of it is taken, and to any other refused as not held.
    pub held_content: Mutex<std::collections::HashSet<[u8; 32]>>,
    /// Every reference offered, taken or not.
    pub bulk_references: Mutex<Vec<CapturedBulkReference>>,
    /// Content the peer withdrew.
    pub revoked_content: Mutex<Vec<[u8; 32]>>,
    pub acks: Mutex<Vec<CapturedAck>>,
    pub state_changes: Mutex<Vec<CapturedStateChange>>,
    /// How each session that ended, ended.
    pub session_ends: Mutex<Vec<(ConnectionInfo, crate::v4::io::read_task::SessionOutcome)>>,
    pub arena_writes: Mutex<Vec<CapturedArenaWrite>>,
    pub dmabuf_refs: Mutex<Vec<CapturedDmaBufRef>>,
}

impl MockRouter {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Hold this application inside each delivery of a bulk chunk, after
    /// the chunk is recorded, for as long as what is returned lives: an
    /// application that does not return from its delivery, and so does
    /// not let go of the chunk's buffer.
    pub fn hold_bulk_chunks(self: &Arc<Self>) -> HeldDeliveries {
        let gate = Arc::new(Gate::default());
        *self.bulk_chunk_gate.lock() = Some(Arc::clone(&gate));
        HeldDeliveries { router: Arc::clone(self), gate }
    }

    /// Record `what` in `list`, and say that something was recorded
    /// (`fixture::observed`): a test waiting for it looks again.
    fn record<T>(list: &Mutex<Vec<T>>, what: T) {
        list.lock().push(what);
        super::observed().happened();
    }

    /// Whether a delivery is taken, by `refuse_deliveries`.
    fn take(&self) -> Delivery {
        match *self.refuse_deliveries.lock() {
            Some(code) => Err(Refused(code)),
            None => Ok(()),
        }
    }
}

impl FrameRouter for MockRouter {
    /// Record the request and answer it with its own payload; or, while
    /// `reject_requests` is set, reject it; or, while
    /// `leave_requests_unanswered` is set, keep its answer.
    fn on_request(&self, info: &ConnectionInfo, request: Request) -> Delivery {
        let Request { message_id, sender_clearance, payload, reply_within, answer } = request;
        if let Some(reason) = *self.refuse_deliveries.lock() {
            return Err(answer.refuse(reason));
        }
        Self::record(&self.requests, CapturedRequest { info: info.clone(), message_id, sender_clearance, payload: payload.clone(), reply_within });
        if *self.leave_requests_unanswered.lock() {
            self.unanswered.lock().push(answer);
            return Ok(());
        }
        let rejected = *self.reject_requests.lock();
        let answered = match rejected {
            Some(reason) => answer.reject(reason, "not answered"),
            None => answer.reply(0x03, &payload),
        };
        match answered {
            Ok(()) => Ok(()),
            // The connection is ending, and nobody is left to answer.
            Err(NotAnswered { answer, why: SendFrameError::Closed }) => {
                drop(answer);
                Ok(())
            }
            // An echo beyond a frame cannot be given without waiting: it
            // is given from a task of the application's own, its body
            // sent ahead of it (`Answer::reply_when_room`).
            Err(NotAnswered { answer, why: SendFrameError::TooLarge { .. } }) => {
                let conn_id = info.conn_id;
                tokio::spawn(async move {
                    if let Err(not_answered) = answer.reply_when_room(0x03, &payload).await {
                        tracing::error!(conn_id, %message_id, %not_answered, "MockRouter: an answer beyond a frame not sent");
                    }
                });
                Ok(())
            }
            // The session's outbound queue is full: the request is
            // refused, as a server that cannot answer now refuses it.
            Err(NotAnswered { answer, why: error @ SendFrameError::Full }) => {
                tracing::warn!(conn_id = info.conn_id, %message_id, %error, "MockRouter: DATAGRAM_REPLY not queued");
                Err(answer.refuse(FailureCode::BackpressureExhausted))
            }
        }
    }

    fn on_notify(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.take()?;
        Self::record(&self.notifications, CapturedNotify { info: info.clone(), message_id, sender_clearance, payload });
        Ok(())
    }

    fn on_publish(&self, info: &ConnectionInfo, topic_hash: &[u8; 32], event_seq: u32, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.take()?;
        let publish = CapturedPublish { info: info.clone(), topic_hash: *topic_hash, event_seq, sender_clearance, payload };
        Self::record(&self.publishes, publish);
        Ok(())
    }

    fn on_subscribed(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid, topics: &mut dyn Iterator<Item = [u8; 32]>) {
        Self::record(&self.subscribed, (subscription_id, topics.collect()));
    }

    fn on_subscription_refused(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid, reason: FailureCode) {
        Self::record(&self.subscriptions_refused, (subscription_id, reason));
    }

    fn on_unsubscribed(&self, _info: &ConnectionInfo, subscription_id: uuid::Uuid) {
        Self::record(&self.unsubscribed, subscription_id);
    }

    fn on_reply(&self, info: &ConnectionInfo, message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes) {
        Self::record(&self.replies, CapturedReply { info: info.clone(), message_id, correlation_id, status_phase, payload });
    }

    fn on_reject(&self, info: &ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        let reject = CapturedReject { info: info.clone(), rejected_message_id, reason_code, detail: detail.to_owned() };
        Self::record(&self.rejects, reject);
    }

    fn on_bulk_complete(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        let complete = CapturedBulkComplete { info: info.clone(), stream_id, transfer_id, total_bytes, total_chunks };
        Self::record(&self.bulk_completes, complete);
    }

    fn on_bulk_failed(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, reason: &str) {
        let failed = CapturedBulkFailed { info: info.clone(), stream_id, transfer_id, reason: reason.to_owned() };
        Self::record(&self.bulk_failures, failed);
    }

    fn on_bulk_acknowledged(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        let acknowledged = CapturedBulkComplete { info: info.clone(), stream_id, transfer_id, total_bytes, total_chunks };
        Self::record(&self.bulk_acknowledgements, acknowledged);
    }

    fn on_bulk_refused(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    ) {
        let refused =
            CapturedBulkRefused { info: info.clone(), stream_id, transfer_id, reason_code, chunk_index, detail: detail.to_owned() };
        Self::record(&self.bulk_refusals, refused);
    }

    /// The record keeps a copy of the chunk and the buffer is let go when
    /// this returns: a test's record that kept every buffer would hold
    /// every chunk against its sender's credit.
    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, chunk_index: u32, data: HeldBuf) {
        let chunk = CapturedBulkChunk { info: info.clone(), stream_id, transfer_id, chunk_index, data: data.to_vec() };
        Self::record(&self.bulk_chunks, chunk);
        let gate = self.bulk_chunk_gate.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    fn on_bulk_suspended(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) {
        Self::record(&self.bulk_suspensions, CapturedHeld { info: info.clone(), stream_id, transfer_id, held });
    }

    fn on_bulk_resume(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) -> Delivery {
        let refused = *self.refuse_resumes.lock();
        Self::record(&self.bulk_resumes, CapturedHeld { info: info.clone(), stream_id, transfer_id, held });
        refused.map_or(Ok(()), |code| Err(Refused(code)))
    }

    fn on_bulk_held(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) {
        Self::record(&self.bulk_held, CapturedHeld { info: info.clone(), stream_id, transfer_id, held });
    }

    fn on_bulk_reference(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, content_hash: &[u8; 32], total_bytes: u64) -> Delivery {
        let held = self.held_content.lock().contains(content_hash);
        let reference = CapturedBulkReference { info: info.clone(), stream_id, transfer_id, content_hash: *content_hash, total_bytes };
        Self::record(&self.bulk_references, reference);
        if held { Ok(()) } else { Err(Refused(FailureCode::DedupCacheMiss)) }
    }

    fn on_content_revoked(&self, _info: &ConnectionInfo, content_hash: &[u8; 32]) {
        self.held_content.lock().remove(content_hash);
        Self::record(&self.revoked_content, *content_hash);
    }

    fn on_ack(&self, info: &ConnectionInfo, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        Self::record(&self.acks, CapturedAck { info: info.clone(), message_ids: message_ids.collect() });
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        Self::record(&self.state_changes, CapturedStateChange { info: info.clone(), old_phase, new_phase });
    }

    fn on_session_ended(&self, info: &ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome) {
        Self::record(&self.session_ends, (info.clone(), outcome.clone()));
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: SlotData<'_>) {
        Self::record(&self.arena_writes, CapturedArenaWrite { info: info.clone(), shmref: *shmref, data: data.to_vec() });
    }

    fn on_dmabuf_ref(
        &self,
        info: &ConnectionInfo,
        dmabuf: &DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    ) {
        Self::record(&self.dmabuf_refs, CapturedDmaBufRef { info: info.clone(), dmabuf: *dmabuf, buffer, fence });
    }
}

/// One connection's router, as a server's factory makes one for each:
/// everything it is told goes to `router`, which the server's connections
/// share, and which answers each request through the answer it came with.
pub struct ReplyRouter {
    pub router: Arc<MockRouter>,
}

impl FrameRouter for ReplyRouter {
    fn on_request(&self, info: &ConnectionInfo, request: Request) -> Delivery {
        self.router.on_request(info, request)
    }

    fn on_notify(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.router.on_notify(info, message_id, sender_clearance, payload)
    }

    fn on_publish(&self, info: &ConnectionInfo, topic_hash: &[u8; 32], event_seq: u32, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.router.on_publish(info, topic_hash, event_seq, sender_clearance, payload)
    }

    fn on_subscribed(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, topics: &mut dyn Iterator<Item = [u8; 32]>) {
        self.router.on_subscribed(info, subscription_id, topics);
    }

    fn on_subscription_refused(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, reason: FailureCode) {
        self.router.on_subscription_refused(info, subscription_id, reason);
    }

    fn on_unsubscribed(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid) {
        self.router.on_unsubscribed(info, subscription_id);
    }

    fn on_reply(&self, info: &ConnectionInfo, message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes) {
        self.router.on_reply(info, message_id, correlation_id, status_phase, payload);
    }

    fn on_reject(&self, info: &ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        self.router.on_reject(info, rejected_message_id, reason_code, detail);
    }

    fn on_bulk_complete(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        self.router.on_bulk_complete(info, stream_id, transfer_id, total_bytes, total_chunks);
    }

    fn on_bulk_failed(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, reason: &str) {
        self.router.on_bulk_failed(info, stream_id, transfer_id, reason);
    }

    fn on_bulk_acknowledged(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        self.router.on_bulk_acknowledged(info, stream_id, transfer_id, total_bytes, total_chunks);
    }

    fn on_bulk_refused(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    ) {
        self.router.on_bulk_refused(info, stream_id, transfer_id, reason_code, chunk_index, detail);
    }

    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, chunk_index: u32, data: HeldBuf) {
        self.router.on_bulk_chunk(info, stream_id, transfer_id, chunk_index, data);
    }

    fn on_bulk_suspended(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) {
        self.router.on_bulk_suspended(info, stream_id, transfer_id, held);
    }

    fn on_bulk_resume(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) -> Delivery {
        self.router.on_bulk_resume(info, stream_id, transfer_id, held)
    }

    fn on_bulk_held(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: Held) {
        self.router.on_bulk_held(info, stream_id, transfer_id, held);
    }

    fn on_bulk_reference(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, content_hash: &[u8; 32], total_bytes: u64) -> Delivery {
        self.router.on_bulk_reference(info, stream_id, transfer_id, content_hash, total_bytes)
    }

    fn on_content_revoked(&self, info: &ConnectionInfo, content_hash: &[u8; 32]) {
        self.router.on_content_revoked(info, content_hash);
    }

    fn on_ack(&self, info: &ConnectionInfo, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        self.router.on_ack(info, message_ids);
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        self.router.on_connection_state_change(info, old_phase, new_phase);
    }

    fn on_session_ended(&self, info: &ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome) {
        self.router.on_session_ended(info, outcome);
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: SlotData<'_>) {
        self.router.on_arena_write(info, shmref, data);
    }

    fn on_dmabuf_ref(
        &self,
        info: &ConnectionInfo,
        dmabuf: &DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    ) {
        self.router.on_dmabuf_ref(info, dmabuf, buffer, fence);
    }
}
