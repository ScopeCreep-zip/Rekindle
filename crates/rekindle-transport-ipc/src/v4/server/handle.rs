//! ConnectionHandle — per-connection public API given to the router factory.

use std::sync::Arc;

use tokio::sync::mpsc;
use uuid::Uuid;

use crate::v4::audit::chain::Statement;
use crate::v4::bulk::send::BulkSender;
use crate::v4::client::send::SendState;
use crate::v4::client::{
    BulkDelivered, BulkError, ReplyPayload, RequestReplyError, RotateError, SendDelivered, SendError, SubscribeError,
    TransferDeadline,
};
use crate::v4::io::control_loop::lane::data::{self, ConnectionClosed, DataCommand};
use crate::v4::io::control_loop::shared_state::SharedAuditLinks;
use crate::v4::socket::PeerCredentials;
#[cfg(target_os = "linux")]
use crate::v4::streaming::send::StreamingSender;
use crate::v4::topics::{PublishError, Published, Publisher, Topic};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::{OutboundFrame, OutboundSender, SendFrameError};

/// Per-connection handle given to the router factory after handshake.
///
/// The factory uses this to construct a per-connection FrameRouter that
/// acts on its peer through it: asks it, publishes to it, sends it
/// transfers. The peer's requests are answered through the answer each is
/// given with (`router::Answer`), not through this. A method that is not
/// `async` never waits, and may be called from a router's callback.
#[derive(Clone)]
pub struct ConnectionHandle {
    /// Queues frames for this connection's peer: bounded in bytes by the
    /// session's send window, and refusing a frame larger than its lane
    /// carries (`wire::outbound::OutboundSender`).
    pub outbound_tx: OutboundSender,
    /// Send bulk data to this client via rayon parallel encryption.
    pub bulk_sender: BulkSender,
    /// Publishes events to this client, where it subscribed to their
    /// topics ([`Self::publish`]).
    pub publisher: Publisher,
    /// This end's calls to the peer that await its answer, and the record
    /// they are settled from: the same one a dialler's client has
    /// (`client::send::SendState`, `client::send::Calls`).
    pub(crate) calls: Arc<SendState>,
    /// Tier-aware streaming sender — routes to arena or inline automatically.
    #[cfg(target_os = "linux")]
    pub streaming_sender: Option<StreamingSender>,
    /// Connection metadata.
    pub conn_id: u64,
    pub session_id: Uuid,
    /// The peer's id: BLAKE3 of the static key Noise authenticated.
    pub peer_id: [u8; 32],
    /// The name the admission policy admitted the peer under, if any.
    pub principal: Option<Arc<str>>,
    /// The peer process's kernel credentials, latched at connect.
    pub peer_credentials: PeerCredentials,
    pub agreed_clearance: Clearance,
    pub active_capabilities: CapabilityBits,
    /// The connection's Data lane commands.
    pub(crate) data_command_tx: mpsc::Sender<DataCommand>,
    /// The audit chains' published positions.
    pub(crate) audit_links: Arc<SharedAuditLinks>,
}

impl ConnectionHandle {
    /// What this end states of its outbound audit chain now: its link when
    /// every packet it has sent below the position was chained. The peer
    /// holds the same link in its inbound chain there.
    #[must_use]
    pub fn outbound_chain(&self) -> Statement {
        self.audit_links.outbound.load()
    }

    /// What this end states of its inbound audit chain now: its link when
    /// every packet of the peer's below the position was chained.
    #[must_use]
    pub fn inbound_chain(&self) -> Statement {
        self.audit_links.inbound.load()
    }

    /// Ask this connection's peer `payload`, at the clearance `level`,
    /// and wait up to `within` for
    /// its application's answer: `IpcClient::request_reply`, from the
    /// listener's end, by the same code. The peer's application takes it
    /// as a request and answers it through the answer it is given with
    /// it (`router::Answer`).
    ///
    /// The router is told of the answer as of every frame
    /// (`FrameRouter::on_reply`, `on_reject`), and the asker has it.
    ///
    /// It waits, so it is not for a router's callback: a router that must
    /// ask one peer in order to answer another takes the request
    /// (`on_request` returns `Ok`), asks from a task of its own, and
    /// answers through the request's `router::Answer` when it has the
    /// answer.
    ///
    /// # Errors
    ///
    /// `AboveClearance` for a level above the session's; `Rejected` with
    /// the peer's reason; `Timeout`; `NotQueued` for a
    /// payload its lane does not carry; `SessionEnded`, with how it ended,
    /// when the session has ended or ends first.
    pub async fn request_reply(
        &self,
        payload: &[u8],
        level: Clearance,
        within: std::time::Duration,
    ) -> Result<ReplyPayload, RequestReplyError> {
        self.calls.request_reply(payload, level, within).await
    }

    /// Send this connection's peer the request `payload`, at the clearance
    /// `level`, and wait up to `within` for its application to take it
    /// (`IpcClient::send_request`).
    ///
    /// # Errors
    ///
    /// As `IpcClient::send_request`.
    pub async fn send_request(&self, payload: &[u8], level: Clearance, within: std::time::Duration) -> Result<SendDelivered, SendError> {
        self.calls.send_request(payload, level, within).await
    }

    /// Tell this connection's peer `payload`, at the clearance `level`
    /// (`IpcClient::send_notify`). It waits for room in the session's send
    /// window, so it is not for a router's callback.
    ///
    /// # Errors
    ///
    /// As `IpcClient::send_notify`.
    pub async fn send_notify(&self, payload: &[u8], level: Clearance) -> Result<(), crate::v4::client::ClientError> {
        self.calls.send_notify(payload, level).await
    }

    /// Send `payload` to this connection's peer as the transfer
    /// `transfer_id` on `stream_id` and wait for its acknowledgement
    /// (`IpcClient::send_bulk`).
    ///
    /// # Errors
    ///
    /// As `IpcClient::send_bulk`.
    pub async fn send_bulk(
        &self,
        stream_id: u8,
        transfer_id: Uuid,
        payload: bytes::Bytes,
        deadline: impl Into<TransferDeadline>,
    ) -> Result<BulkDelivered, BulkError> {
        self.calls.send_bulk(stream_id, transfer_id, payload, deadline.into()).await
    }

    /// Continue the interrupted transfer `transfer_id` to this
    /// connection's peer (`IpcClient::resume_bulk`).
    ///
    /// # Errors
    ///
    /// As `IpcClient::resume_bulk`.
    pub async fn resume_bulk(
        &self,
        stream_id: u8,
        transfer_id: Uuid,
        payload: bytes::Bytes,
        deadline: impl Into<TransferDeadline>,
    ) -> Result<BulkDelivered, BulkError> {
        self.calls.resume_bulk(stream_id, transfer_id, payload, deadline.into()).await
    }

    /// Offer this connection's peer a transfer on `stream_id` by naming
    /// its content, and wait up to `within` for its answer
    /// (`IpcClient::send_bulk_reference`).
    ///
    /// # Errors
    ///
    /// As `IpcClient::send_bulk_reference`.
    pub async fn send_bulk_reference(
        &self,
        stream_id: u8,
        content_hash: [u8; 32],
        total_bytes: u64,
        within: std::time::Duration,
    ) -> Result<BulkDelivered, BulkError> {
        self.calls.send_bulk_reference(stream_id, content_hash, total_bytes, within).await
    }

    /// Cancel this end's transfer on `stream_id`, if one is awaited
    /// (`IpcClient::cancel_bulk`): its `send_bulk` returns `Cancelled`,
    /// and the peer keeps what it holds of it if the session keeps
    /// interrupted transfers.
    pub fn cancel_bulk(&self, stream_id: u8) {
        self.calls.cancel_bulk(stream_id);
    }

    /// End this end's transfer `transfer_id` for good, for `reason`
    /// (`IpcClient::abandon_bulk`): awaited on `stream_id`, its
    /// `send_bulk` returns `Cancelled`; suspended at the peer, it is kept
    /// there no longer.
    pub fn abandon_bulk(&self, stream_id: u8, transfer_id: Uuid, reason: FailureCode) {
        self.calls.abandon_bulk(stream_id, transfer_id, reason);
    }

    /// Rotate the session's keys and wait for the rotation to complete
    /// (`IpcClient::rotate_keys`). Rotations both ends start at once are
    /// one rotation, the dialler's.
    ///
    /// # Errors
    ///
    /// As `IpcClient::rotate_keys`.
    pub async fn rotate_keys(&self) -> Result<(), RotateError> {
        self.calls.rotate_keys().await
    }

    /// Publish `payload` on `topic`, at the clearance `level`, to this
    /// connection's peer, if the session agreed that clearance and a
    /// subscription of the peer's wants it (`topics::Publisher::publish`).
    /// To publish to every connection of a server, `IpcServer::topics`.
    ///
    /// # Errors
    ///
    /// As [`Publisher::publish`].
    pub fn publish(&self, topic: &Topic, level: Clearance, payload: &[u8]) -> Result<Published, PublishError> {
        self.publisher.publish(topic, level, payload)
    }

    /// Ask this connection's peer to publish its events on `topics` that
    /// pass `conditions`, as the subscription `subscription_id`
    /// (CHANNEL_SUBSCRIBE). The peer's answer comes to the router
    /// (`FrameRouter::on_subscribed`, `on_subscription_refused`), and its
    /// events after it (`on_publish`).
    ///
    /// # Errors
    ///
    /// `NoTopic`; `Encode` for a request that does not fit its frame;
    /// `NotQueued` when the session's send window has no room;
    /// `SessionEnded`.
    pub fn subscribe(&self, subscription_id: Uuid, topics: &[Topic], conditions: &[u8]) -> Result<(), SubscribeError> {
        if topics.is_empty() {
            return Err(SubscribeError::NoTopic);
        }
        let named = topics.iter().map(|topic| (topic.hash(), topic.name()));
        let request = OutboundFrame::subscribe(subscription_id, named, conditions).map_err(SubscribeError::Encode)?;
        Ok(self.outbound_tx.send(request)?)
    }

    /// End the subscription `subscription_id`'s interest in `topics` at
    /// this connection's peer, or the subscription when none is named
    /// (CHANNEL_UNSUBSCRIBE). The peer's answer comes to the router
    /// (`FrameRouter::on_unsubscribed`).
    ///
    /// # Errors
    ///
    /// As [`Self::subscribe`], less `NoTopic`.
    pub fn unsubscribe(&self, subscription_id: Uuid, topics: &[Topic]) -> Result<(), SubscribeError> {
        let hashes: Vec<[u8; 32]> = topics.iter().map(|topic| *topic.hash()).collect();
        let request = OutboundFrame::unsubscribe(subscription_id, &hashes).map_err(SubscribeError::Encode)?;
        Ok(self.outbound_tx.send(request)?)
    }

    /// Tell the peer that the content `content_hash` names is withdrawn
    /// (CHANNEL_REVOKE; `FrameRouter::on_content_revoked` at its end).
    ///
    /// # Errors
    ///
    /// As [`OutboundSender::send`].
    pub fn revoke_content(&self, content_hash: [u8; 32]) -> Result<(), SendFrameError> {
        self.outbound_tx.send(OutboundFrame::revoke_content(content_hash))
    }

    /// Abandon the peer's inbound transfer on `stream_id`
    /// (`lane::data::abandon_inbound`); the router hears its end as
    /// `FrameRouter::on_bulk_failed`. Waits for room among the Data
    /// lane's commands: not for a router's callback.
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn abandon_inbound(&self, stream_id: u8) -> Result<(), ConnectionClosed> {
        data::abandon_inbound(&self.data_command_tx, stream_id).await
    }

    /// Forget the peer's suspended transfer `transfer_id`
    /// (`lane::data::forget_suspended`): the application no longer holds
    /// what it was given of it (`FrameRouter::on_bulk_suspended`), so it
    /// is kept no longer for the peer to continue. The router of the
    /// session that suspended it hears its end as
    /// `FrameRouter::on_bulk_failed`. Waits as [`Self::abandon_inbound`].
    ///
    /// # Errors
    ///
    /// `ConnectionClosed` when the connection's lanes have ended.
    pub async fn forget_suspended(&self, transfer_id: Uuid) -> Result<(), ConnectionClosed> {
        data::forget_suspended(&self.data_command_tx, transfer_id).await
    }
}
