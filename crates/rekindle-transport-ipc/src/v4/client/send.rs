//! Outbound operations — request/reply, bulk transfer, subscription.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use crate::v4::clock::{self, Instant};
use tokio::sync::oneshot;

use crate::v4::bulk::send::{BulkSendError, BulkSender};
use crate::v4::codec::channel::goodbye as goodbye_codec;
use crate::v4::codec::CodecError;
use crate::v4::codec::datagram::request as request_codec;
use crate::v4::codec::datagram::notify as notify_codec;
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, OutboundSender, Payload};
use crate::v4::wire::clearance::Clearance;

use super::types::{
    ClientError, SendDelivered, SendError, BulkDelivered, BulkError, ClientPhase,
    ReplyPayload, ReplySender, RequestReplyError, RotateError,
};

pub(crate) struct AckWaiter {
    pub tx: oneshot::Sender<Result<(), SendError>>,
}

pub(crate) struct BulkWaiter {
    /// The transfer awaited: its STREAM_ACK resolves the waiter, its
    /// STREAM_CANCEL names it.
    pub transfer_id: uuid::Uuid,
    pub tx: oneshot::Sender<Result<BulkDelivered, BulkError>>,
    pub started_at: Instant,
}

pub(crate) struct SendState {
    pub outbound_tx: OutboundSender,
    pub command_tx: tokio::sync::mpsc::Sender<ControlCommand>,
    pub bulk_sender: BulkSender,
    pub pending_acks: Arc<Mutex<HashMap<uuid::Uuid, AckWaiter>>>,
    pub pending_bulk: Arc<Mutex<HashMap<u8, BulkWaiter>>>,
    pub pending_replies: Arc<Mutex<HashMap<uuid::Uuid, ReplySender>>>,
    pub phase: Arc<Mutex<ClientPhase>>,
    pub agreed_clearance: Clearance,
    /// How long the session's end is given once this end has said GOODBYE
    /// (`config::Deadlines::drain`): what the peer is told, and what the
    /// client waits before it forces the close.
    pub drain: Duration,
}

impl SendState {
    /// The DATAGRAM_REQUEST frame carrying `payload` as `message_id`, to be
    /// answered within `timeout`.
    fn request_frame(&self, message_id: uuid::Uuid, payload: &[u8], timeout: Duration) -> Result<OutboundFrame, CodecError> {
        let request = request_codec::DatagramRequestPayload {
            message_id,
            reply_timeout_ms: u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX),
            sender_clearance: self.agreed_clearance,
            application_payload: payload,
            conditions: &[],
        };
        let payload = Payload::try_write(|buf| request_codec::encode(&request, buf))?;
        Ok(OutboundFrame::Datagram { kind: crate::v4::wire::frame_kind::DatagramKind::Request, payload })
    }

    pub async fn send_request(
        &self,
        payload: &[u8],
        ack_timeout: Duration,
    ) -> Result<SendDelivered, SendError> {
        let phase = *self.phase.lock();
        if !phase.can_send() {
            tracing::error!(?phase, "send_request: phase not sendable");
            return Err(SendError::ConnectionNotActive);
        }

        let message_id = uuid::Uuid::now_v7();
        tracing::debug!(
            %message_id,
            payload_len = payload.len(),
            timeout_ms = ack_timeout.as_millis() as u64,
            "send_request: entered"
        );

        let frame = self.request_frame(message_id, payload, ack_timeout)?;

        let (ack_tx, ack_rx) = oneshot::channel();
        self.pending_acks.lock().insert(message_id, AckWaiter { tx: ack_tx });

        // The caller's timeout covers the whole of it: the wait for room in
        // the session's outbound queue, and the wait for the ACK.
        let acknowledged = tokio::time::timeout(ack_timeout, async {
            if let Err(error) = self.outbound_tx.send_when_room(frame).await {
                tracing::error!(%message_id, %error, "send_request: not queued");
                return Ok(Err(SendError::from(error)));
            }
            tracing::debug!(%message_id, "send_request: queued, awaiting ACK");
            ack_rx.await
        })
        .await;

        match acknowledged {
            Ok(Ok(Ok(()))) => {
                tracing::debug!(%message_id, "send_request: ACK received");
                Ok(SendDelivered)
            }
            Ok(Ok(Err(send_err))) => {
                self.pending_acks.lock().remove(&message_id);
                tracing::error!(%message_id, error = ?send_err, "send_request: not sent, or refused by the peer");
                Err(send_err)
            }
            Ok(Err(_)) => {
                tracing::error!(%message_id, "send_request: ack channel closed");
                Err(SendError::WriteFailed("channel closed".into()))
            }
            Err(_) => {
                self.pending_acks.lock().remove(&message_id);
                tracing::error!(%message_id, timeout_ms = ack_timeout.as_millis() as u64, "send_request: ACK timeout");
                Err(SendError::AckTimeout)
            }
        }
    }

    pub async fn request_reply(
        &self,
        payload: &[u8],
        reply_timeout: Duration,
    ) -> Result<ReplyPayload, RequestReplyError> {
        let phase = *self.phase.lock();
        if !phase.can_send() {
            tracing::error!(?phase, "request_reply: phase not sendable");
            return Err(RequestReplyError::ConnectionNotActive);
        }

        let message_id = uuid::Uuid::now_v7();
        tracing::debug!(
            %message_id,
            payload_len = payload.len(),
            timeout_ms = reply_timeout.as_millis() as u64,
            "request_reply: entered"
        );

        let frame = self.request_frame(message_id, payload, reply_timeout)?;

        let (reply_tx, reply_rx) = oneshot::channel();
        self.pending_replies.lock().insert(message_id, reply_tx);

        // The caller's timeout covers the whole of it: the wait for room in
        // the session's outbound queue, and the wait for the reply.
        let replied = tokio::time::timeout(reply_timeout, async {
            if let Err(error) = self.outbound_tx.send_when_room(frame).await {
                tracing::error!(%message_id, %error, "request_reply: not queued");
                return Ok(Err(RequestReplyError::from(error)));
            }
            tracing::debug!(%message_id, "request_reply: queued, awaiting reply");
            reply_rx.await
        })
        .await;

        match replied {
            Ok(Ok(result)) => {
                if result.is_err() {
                    self.pending_replies.lock().remove(&message_id);
                }
                tracing::debug!(%message_id, answered = result.is_ok(), "request_reply: settled");
                result
            }
            Ok(Err(_)) => {
                tracing::warn!(%message_id, "request_reply: reply channel closed — connection lost");
                Err(RequestReplyError::ChannelClosed)
            }
            Err(_) => {
                self.pending_replies.lock().remove(&message_id);
                tracing::warn!(
                    %message_id,
                    timeout_ms = reply_timeout.as_millis() as u64,
                    "request_reply: timeout — no reply received",
                );
                Err(RequestReplyError::Timeout)
            }
        }
    }

    pub async fn send_notify(&self, payload: &[u8]) -> Result<(), ClientError> {
        let message_id = uuid::Uuid::now_v7();
        tracing::debug!(
            %message_id,
            payload_len = payload.len(),
            "send_notify: entered"
        );
        let notify = notify_codec::DatagramNotifyPayload {
            message_id,
            sender_clearance: self.agreed_clearance,
            application_payload: payload,
        };
        let payload = Payload::try_write(|buf| notify_codec::encode(&notify, buf))?;

        let notify = OutboundFrame::Datagram { kind: crate::v4::wire::frame_kind::DatagramKind::Notify, payload };
        let result = self.outbound_tx.send_when_room(notify).await;
        match &result {
            Err(error) => tracing::error!(%message_id, %error, "send_notify: not queued"),
            Ok(()) => tracing::debug!(%message_id, "send_notify: sent"),
        }
        result.map_err(ClientError::from)
    }

    pub async fn send_bulk(
        &self,
        stream_id: u8,
        payload: bytes::Bytes,
        ack_timeout: Duration,
    ) -> Result<BulkDelivered, BulkError> {
        let payload_len = payload.len();
        tracing::debug!(
            stream_id,
            payload_len,
            timeout_secs = ack_timeout.as_secs(),
            "send_bulk: entered"
        );

        let phase = *self.phase.lock();
        if !phase.can_send() {
            tracing::error!(stream_id, ?phase, "send_bulk: phase not sendable — returning ConnectionLost");
            return Err(BulkError::ConnectionLost);
        }
        tracing::debug!(stream_id, ?phase, "send_bulk: phase OK");

        {
            let pending = self.pending_bulk.lock();
            if pending.contains_key(&stream_id) {
                tracing::error!(stream_id, "send_bulk: stream_id already busy — returning StreamBusy");
                return Err(BulkError::StreamBusy);
            }
        }
        tracing::debug!(stream_id, "send_bulk: stream_id available, registering waiter");

        let transfer_id = uuid::Uuid::now_v7();
        let (result_tx, result_rx) = oneshot::channel();
        self.pending_bulk.lock().insert(stream_id, BulkWaiter {
            transfer_id,
            tx: result_tx,
            started_at: clock::now(),
        });

        tracing::debug!(stream_id, %transfer_id, "send_bulk: calling bulk_sender.send()");
        let chunk_count = match self.bulk_sender.send(stream_id, transfer_id, payload, self.agreed_clearance).await {
            Ok(count) => {
                tracing::debug!(stream_id, chunk_count = count, "send_bulk: bulk_sender.send() returned OK");
                count
            }
            // Stopped by `cancel_bulk` or the peer's STREAM_NACK, either of
            // which resolved the waiter with its reason.
            Err(BulkSendError::Stopped) => {
                return match result_rx.await {
                    Ok(Err(reason)) => Err(reason),
                    // Not dispatched in full, so it cannot have completed.
                    Ok(Ok(_)) => Err(BulkError::Cancelled),
                    Err(_) => Err(BulkError::ConnectionLost),
                };
            }
            Err(e) => {
                tracing::error!(stream_id, error = ?e, "send_bulk: bulk_sender.send() failed");
                self.pending_bulk.lock().remove(&stream_id);
                return Err(match e {
                    BulkSendError::PayloadTooLarge { bytes } => BulkError::PayloadTooLarge { bytes },
                    BulkSendError::ConnectionLost | BulkSendError::Stopped => BulkError::ConnectionLost,
                });
            }
        };

        tracing::debug!(stream_id, chunk_count, timeout_secs = ack_timeout.as_secs(), "send_bulk: awaiting STREAM_ACK");
        match tokio::time::timeout(ack_timeout, result_rx).await {
            Ok(Ok(result)) => {
                tracing::debug!(stream_id, "send_bulk: ACK received");
                result
            }
            Ok(Err(_)) => {
                tracing::error!(stream_id, "send_bulk: pending_bulk oneshot closed — connection lost");
                Err(BulkError::ConnectionLost)
            }
            Err(_) => {
                tracing::error!(stream_id, chunk_count, timeout_secs = ack_timeout.as_secs(),
                    "send_bulk: ACK TIMEOUT — FIN/ACK cycle did not complete");
                self.pending_bulk.lock().remove(&stream_id);
                Err(BulkError::AckTimeout {
                    bytes_sent: u64::try_from(payload_len).unwrap_or(u64::MAX),
                    chunks_sent: u64::from(chunk_count),
                })
            }
        }
    }

    pub async fn cancel_bulk(&self, stream_id: u8) {
        use crate::v4::codec::stream::cancel as cancel_codec;
        use crate::v4::wire::frame_kind::StreamKind;

        tracing::debug!(stream_id, "cancel_bulk: entered");
        let waiter = self.pending_bulk.lock().remove(&stream_id);
        if let Some(waiter) = waiter {
            // No further chunk of it is sequenced.
            self.bulk_sender.stop(stream_id);
            tracing::debug!(stream_id, transfer_id = %waiter.transfer_id, "cancel_bulk: waiter found, sending STREAM_CANCEL");
            // The receiver records its own progress for a resume; the
            // sender's counts are not needed by it.
            let cancel = cancel_codec::StreamCancelPayload {
                transfer_id: waiter.transfer_id,
                bytes_through: 0,
                chunks_through: 0,
            };
            let cancel = OutboundFrame::Data {
                stream_id,
                kind: StreamKind::Cancel,
                chunk_index: 0,
                payload: Payload::write(|buf| cancel_codec::encode(&cancel, buf)),
            };
            if let Err(error) = self.outbound_tx.send_when_room(cancel).await {
                tracing::debug!(stream_id, %error, "cancel_bulk: STREAM_CANCEL not queued");
            }
            let _ = waiter.tx.send(Err(BulkError::Cancelled));
            tracing::debug!(stream_id, "cancel_bulk: cancel sent, waiter resolved");
        } else {
            tracing::debug!(stream_id, "cancel_bulk: no waiter — nothing to cancel");
        }
    }

    pub async fn rotate_keys(&self) -> Result<(), RotateError> {
        if !self.phase.lock().can_send() {
            return Err(RotateError::ConnectionNotActive);
        }
        let (done, rotated) = oneshot::channel();
        self.command_tx.send(ControlCommand::Rotate { done }).await.map_err(|_| RotateError::ConnectionLost)?;
        rotated.await.map_err(|_| RotateError::ConnectionLost)?.map_err(RotateError::Refused)
    }

    pub(crate) async fn send_goodbye(&self) -> Result<(), ClientError> {
        tracing::debug!("send_goodbye: entered");
        let goodbye = goodbye_codec::GoodbyePayload {
            reason: None,
            drain_timeout_ms: u32::try_from(self.drain.as_millis()).unwrap_or(u32::MAX),
            final_session_seq: 0,
        };
        let goodbye = OutboundFrame::Channel {
            kind: crate::v4::wire::frame_kind::ChannelKind::Goodbye,
            payload: Payload::write(|buf| goodbye_codec::encode(&goodbye, buf)),
        };
        let result = self.outbound_tx.send_when_room(goodbye).await;
        match &result {
            Err(error) => tracing::error!(%error, "send_goodbye: not queued"),
            Ok(()) => tracing::debug!("send_goodbye: GOODBYE sent"),
        }
        result.map_err(ClientError::from)
    }
}
