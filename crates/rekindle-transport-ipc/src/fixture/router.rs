//! The routers tests and benches stand in for an application with:
//! [`MockRouter`] records every delivery, [`ReplyRouter`] also answers each
//! request with its own payload.

use std::sync::Arc;

use bytes::Bytes;
use parking_lot::Mutex;

use crate::v4::codec::datagram::reply;
use crate::v4::router::{ConnectionInfo, ConnectionPhase, Delivery, FrameRouter, Refused};
use crate::v4::server::ConnectionHandle;
use crate::v4::streaming::dmabuf::DmaBufRef;
use crate::v4::streaming::shared_arena::SharedMemRef;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::DatagramKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload, SendFrameError};

#[derive(Debug, Clone)]
pub struct CapturedRequest {
    pub info: ConnectionInfo,
    pub message_id: uuid::Uuid,
    pub sender_clearance: Clearance,
    pub payload: Bytes,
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
    pub subscription_id: uuid::Uuid,
    pub topic_hash: [u8; 32],
    pub event_seq: u32,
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
    pub reason_code: FailureCode,
    pub chunk_index: u32,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct CapturedBulkChunk {
    pub info: ConnectionInfo,
    pub stream_id: u8,
    pub chunk_index: u32,
    pub data: Vec<u8>,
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

/// Holds whoever passes it until it is opened: for a test to keep an
/// application inside a delivery, as a slow one would be.
#[derive(Default)]
pub struct Gate {
    open: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
}

impl Gate {
    /// Let everyone held, and everyone after, through.
    pub fn open(&self) {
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
    /// is recorded: an application that does not return from its delivery,
    /// and so does not let go of the chunk's buffer.
    pub bulk_chunk_gate: Mutex<Option<Arc<Gate>>>,
    /// When set, requests, notifications and publishes are refused with
    /// this code and not recorded: an application that does not take them.
    pub refuse_deliveries: Mutex<Option<FailureCode>>,
    pub requests: Mutex<Vec<CapturedRequest>>,
    pub notifications: Mutex<Vec<CapturedNotify>>,
    pub publishes: Mutex<Vec<CapturedPublish>>,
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
    pub acks: Mutex<Vec<CapturedAck>>,
    pub state_changes: Mutex<Vec<CapturedStateChange>>,
    pub arena_writes: Mutex<Vec<CapturedArenaWrite>>,
    pub dmabuf_refs: Mutex<Vec<CapturedDmaBufRef>>,
}

impl MockRouter {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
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
    fn on_request(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.take()?;
        Self::record(&self.requests, CapturedRequest { info: info.clone(), message_id, sender_clearance, payload });
        Ok(())
    }

    fn on_notify(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.take()?;
        Self::record(&self.notifications, CapturedNotify { info: info.clone(), message_id, sender_clearance, payload });
        Ok(())
    }

    fn on_publish(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, topic_hash: &[u8; 32], event_seq: u32, payload: Bytes) -> Delivery {
        self.take()?;
        let publish = CapturedPublish { info: info.clone(), subscription_id, topic_hash: *topic_hash, event_seq, payload };
        Self::record(&self.publishes, publish);
        Ok(())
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

    fn on_bulk_refused(&self, info: &ConnectionInfo, stream_id: u8, reason_code: FailureCode, chunk_index: u32, detail: &str) {
        let refused = CapturedBulkRefused { info: info.clone(), stream_id, reason_code, chunk_index, detail: detail.to_owned() };
        Self::record(&self.bulk_refusals, refused);
    }

    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, chunk_index: u32, data: &[u8]) {
        Self::record(&self.bulk_chunks, CapturedBulkChunk { info: info.clone(), stream_id, chunk_index, data: data.to_vec() });
        let gate = self.bulk_chunk_gate.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    fn on_ack(&self, info: &ConnectionInfo, message_ids: &[uuid::Uuid]) {
        Self::record(&self.acks, CapturedAck { info: info.clone(), message_ids: message_ids.to_vec() });
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        Self::record(&self.state_changes, CapturedStateChange { info: info.clone(), old_phase, new_phase });
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: &[u8]) {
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

/// Records every delivery in `router` and answers each request it takes
/// with a DATAGRAM_REPLY echoing the request's payload, sent on the
/// connection the request arrived on.
pub struct ReplyRouter {
    pub router: Arc<MockRouter>,
    pub conn_handle: ConnectionHandle,
}

impl FrameRouter for ReplyRouter {
    fn on_request(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.router.on_request(info, message_id, sender_clearance, payload.clone())?;
        let echo = reply::DatagramReplyPayload {
            message_id: uuid::Uuid::now_v7(),
            correlation_id: message_id,
            status_phase: 0x03,
            application_payload: &payload,
            status_reason: "",
            status_message: "",
            conditions: &[],
        };
        // The echoed payload arrived in a frame, so it fits one.
        let echo = match Payload::try_write(|buf| reply::encode(&echo, buf)) {
            Ok(echo) => echo,
            Err(error) => {
                tracing::error!(conn_id = info.conn_id, %message_id, %error, "ReplyRouter: DATAGRAM_REPLY not encoded");
                return Err(Refused(FailureCode::FrameTooLarge));
            }
        };
        match self.conn_handle.outbound_tx.send(OutboundFrame::Datagram { kind: DatagramKind::Reply, payload: echo }) {
            Ok(()) => Ok(()),
            // An echo that does not fit the lane: the request is refused.
            Err(error @ SendFrameError::TooLarge { .. }) => {
                tracing::error!(conn_id = info.conn_id, %message_id, %error, "ReplyRouter: DATAGRAM_REPLY not queued");
                Err(Refused(FailureCode::FrameTooLarge))
            }
            // The session's outbound queue is full: the request is
            // refused, as a server that cannot answer now refuses it.
            Err(error @ SendFrameError::Full) => {
                tracing::warn!(conn_id = info.conn_id, %message_id, %error, "ReplyRouter: DATAGRAM_REPLY not queued");
                Err(Refused(FailureCode::BackpressureExhausted))
            }
            // The connection is ending: nobody is left to answer.
            Err(SendFrameError::Closed) => Ok(()),
        }
    }

    fn on_notify(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        self.router.on_notify(info, message_id, sender_clearance, payload)
    }

    fn on_publish(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, topic_hash: &[u8; 32], event_seq: u32, payload: Bytes) -> Delivery {
        self.router.on_publish(info, subscription_id, topic_hash, event_seq, payload)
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

    fn on_bulk_refused(&self, info: &ConnectionInfo, stream_id: u8, reason_code: FailureCode, chunk_index: u32, detail: &str) {
        self.router.on_bulk_refused(info, stream_id, reason_code, chunk_index, detail);
    }

    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, chunk_index: u32, data: &[u8]) {
        self.router.on_bulk_chunk(info, stream_id, chunk_index, data);
    }

    fn on_ack(&self, info: &ConnectionInfo, message_ids: &[uuid::Uuid]) {
        self.router.on_ack(info, message_ids);
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        self.router.on_connection_state_change(info, old_phase, new_phase);
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: &[u8]) {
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
