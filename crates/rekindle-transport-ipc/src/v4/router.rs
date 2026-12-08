//! FrameRouter — the single injection point between transport and application.
//!
//! The transport decodes, authenticates, and routes every frame. Application-visible
//! content is delivered through this trait. Implementations MUST be Send + Sync
//! and non-blocking — a blocking callback starves the connection's read loop.

use std::fmt;
use std::sync::Arc;

use bytes::Bytes;

use crate::v4::stream::flow_control::HeldBuf;
use crate::v4::streaming::{SharedMemRef, SlotData};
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
/// failure code (a NACK naming the delivery) in place of an acknowledgement.
/// The code is one of the protocol's that says why (`RouteDenied`,
/// `RateLimited`, `ClearanceInsufficient`, ...) or one of the
/// application's own (`FailureCode::Application`), which the transport
/// carries to the peer's application and gives no meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused(pub FailureCode);

/// Whether the application took a delivery.
pub type Delivery = Result<(), Refused>;

/// A request of the peer's, as its application is given it
/// (`FrameRouter::on_request`).
#[derive(Debug)]
pub struct Request {
    /// The id the peer's application knows the request by.
    pub message_id: uuid::Uuid,
    /// The clearance the peer sent it at, never above the session's.
    pub sender_clearance: Clearance,
    /// What it asks: a view of the frame's decrypted buffer.
    pub payload: Bytes,
    /// How long the requester said it waits for the answer, counted from
    /// now, when the application is given the request: past it the
    /// session answers for the application (`FailureCode::ReplyTimeout`)
    /// and an answer given after is not sent. It is the bound on whatever
    /// the application does to answer, a call of its own to another peer
    /// included.
    pub reply_within: std::time::Duration,
    /// The one way to answer it.
    pub answer: Answer,
}

/// The answer a request is owed: made by the session for the one request
/// it was given with, and the only way to answer it. It is used once, by
/// whichever task holds it, in the callback that was given the request or
/// later: [`Self::reply`], [`Self::reject`], or [`Self::refuse`] when the
/// application does not take the request at all.
///
/// Dropped unused, it answers for the application that did not: the
/// requester is told `FailureCode::RequestUnanswered` then, and does not
/// wait out its time. An application that takes a request and keeps its
/// answer past the reply time the requester stated has the requester told
/// `FailureCode::ReplyTimeout` at that time, by the session, and what it
/// sends after is not sent.
#[derive(Debug)]
pub struct Answer {
    /// The request's delivery number, which its answer names.
    request: std::num::NonZeroU64,
    answers: Answers,
    /// Whether an answer was queued, or the request refused.
    given: bool,
}

/// How a session's answers are sent: on its outbound queue, and, for an
/// answer too large for a frame, by its sending state, which sends the
/// answer's body ahead of the frame that names it
/// (`codec::datagram::Body`). A handle: every [`Answer`] of the session
/// has one.
#[derive(Clone)]
pub struct Answers {
    outbound: crate::v4::wire::outbound::OutboundSender,
    /// `None` only where there is no session to send a transfer on (an
    /// outbound queue on its own): an answer beyond a frame is then
    /// refused as too large, as it is by the answers that never wait.
    bodies: Option<Arc<crate::v4::client::send::SendState>>,
}

impl Answers {
    /// The answers of the session that sends through `send`.
    pub(crate) fn of(send: Arc<crate::v4::client::send::SendState>) -> Self {
        Self { outbound: send.outbound_tx.clone(), bodies: Some(send) }
    }
}

/// Answers that fit a frame, queued on `outbound`.
impl From<crate::v4::wire::outbound::OutboundSender> for Answers {
    fn from(outbound: crate::v4::wire::outbound::OutboundSender) -> Self {
        Self { outbound, bodies: None }
    }
}

impl fmt::Debug for Answers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Answers").field("sends_bodies", &self.bodies.is_some()).finish_non_exhaustive()
    }
}

/// An answer that was not queued, and why: the [`Answer`] is given back,
/// to give again (when the send window had no room), to give another way
/// (a rejection in place of a reply too large for its lane), or to drop.
#[derive(Debug)]
pub struct NotAnswered {
    pub answer: Answer,
    pub why: crate::v4::wire::outbound::SendFrameError,
}

impl fmt::Display for NotAnswered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "answer not queued: {}", self.why)
    }
}

impl std::error::Error for NotAnswered {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.why)
    }
}

impl Answer {
    /// The answer owed to the request the peer sent as its delivery
    /// `request`, sent through `answers` when it is given.
    pub(crate) fn to(request: std::num::NonZeroU64, answers: Answers) -> Self {
        Self { request, answers, given: false }
    }

    fn queued(mut self, sent: Result<(), crate::v4::wire::outbound::SendFrameError>) -> Result<(), NotAnswered> {
        match sent {
            Ok(()) => {
                self.given = true;
                Ok(())
            }
            Err(why) => Err(NotAnswered { answer: self, why }),
        }
    }

    fn replying(&self, status_phase: u32, body: crate::v4::codec::datagram::Body<'_>) -> crate::v4::wire::outbound::OutboundFrame {
        crate::v4::wire::outbound::OutboundFrame::reply(self.request, status_phase, body)
    }

    fn rejecting(&self, reason: FailureCode, detail: &str) -> crate::v4::wire::outbound::OutboundFrame {
        crate::v4::wire::outbound::OutboundFrame::reject(self.request, reason, detail)
    }

    /// Answer with `payload` and the application's own `status_phase`
    /// (DATAGRAM_REPLY), without waiting: for a router's callback, which
    /// may not wait. An answer beyond a frame cannot be sent without
    /// waiting (its body is sent first, and acknowledged): it is refused
    /// here as too large, and [`Self::reply_when_room`] sends it.
    ///
    /// # Errors
    ///
    /// [`NotAnswered`], as `OutboundSender::send` refuses a frame.
    pub fn reply(self, status_phase: u32, payload: &[u8]) -> Result<(), NotAnswered> {
        let sent = self.answers.outbound.send(self.replying(status_phase, payload.into()));
        self.queued(sent)
    }

    /// Answer as [`Self::reply`] does, waiting for room in the session's
    /// send window: for a task of the application's own, never a router's
    /// callback. An answer beyond a frame, up to
    /// `wire::constants::MAX_MESSAGE_LEN`, is sent as its body first (a
    /// transfer on a body stream, awaited to the requester's
    /// acknowledgement, within the time the session gives a transfer of
    /// its size) and then the reply that names it.
    ///
    /// # Errors
    ///
    /// [`NotAnswered`], as `OutboundSender::send_when_room` refuses a
    /// frame; for an answer beyond a frame, `TooLarge` when it is beyond
    /// a message too, `Full` when the requester did not take its body,
    /// `Closed` when the session ended under it.
    pub async fn reply_when_room(self, status_phase: u32, payload: &[u8]) -> Result<(), NotAnswered> {
        let fits = payload.len() <= self.replying(status_phase, crate::v4::codec::datagram::Body::Inline(&[])).inline_room();
        let Some(send) = self.answers.bodies.clone().filter(|_| !fits) else {
            let sent = self.answers.outbound.send_when_room(self.replying(status_phase, payload.into())).await;
            return self.queued(sent);
        };
        let kind = crate::v4::wire::frame_kind::DatagramKind::Reply;
        let sent = match send.body(kind, payload, crate::v4::client::TransferDeadline::ForItsSize).await {
            Ok(named) => {
                let reply = self.replying(status_phase, crate::v4::codec::datagram::Body::Transfer(named.transfer_id()));
                named.queued_by(self.answers.outbound.send_when_room(reply).await)
            }
            Err(not_sent) => Err(not_sent.into()),
        };
        self.queued(sent)
    }

    /// Refuse to answer the request, which the application took, for
    /// `reason` (DATAGRAM_REJECT), without waiting: the requester is told
    /// at once in place of waiting out its reply time. `reason` is one of
    /// the protocol's codes or the application's own
    /// (`FailureCode::Application`).
    ///
    /// # Errors
    ///
    /// [`NotAnswered`], as `OutboundSender::send` refuses a frame.
    pub fn reject(self, reason: FailureCode, detail: &str) -> Result<(), NotAnswered> {
        let sent = self.answers.outbound.send(self.rejecting(reason, detail));
        self.queued(sent)
    }

    /// Refuse as [`Self::reject`] does, waiting for room in the session's
    /// send window: for a task of the application's own.
    ///
    /// # Errors
    ///
    /// [`NotAnswered`], as `OutboundSender::send_when_room` refuses a
    /// frame.
    pub async fn reject_when_room(self, reason: FailureCode, detail: &str) -> Result<(), NotAnswered> {
        let sent = self.answers.outbound.send_when_room(self.rejecting(reason, detail)).await;
        self.queued(sent)
    }

    /// The application does not take the request, for `reason`: what
    /// `FrameRouter::on_request` returns as its error. The requester is
    /// told by the session, as of any delivery not taken, and no answer
    /// is owed.
    #[must_use]
    pub fn refuse(mut self, reason: FailureCode) -> Refused {
        self.given = true;
        Refused(reason)
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if self.given {
            return;
        }
        // Without room, or with the session ended, nothing is queued: a
        // live session answers for the request at its reply time.
        let told = self.answers.outbound.send(self.rejecting(FailureCode::RequestUnanswered, "the application let go of the request"));
        if let Err(error) = told {
            tracing::debug!(request = self.request.get(), %error, "an unanswered request's rejection not queued");
        }
    }
}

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
    /// A request the peer waits on an answer to. The application takes it
    /// (`Ok`) and answers through `request.answer`, here or later from
    /// any task; the session answers for an application that lets go of
    /// the answer or keeps it past the requester's reply time
    /// ([`Answer`]).
    ///
    /// # Errors
    ///
    /// [`Refused`] when the application does not take it
    /// ([`Answer::refuse`]). A router that returns a refusal of its own
    /// making while it keeps the answer has that answer not sent.
    fn on_request(&self, info: &ConnectionInfo, request: Request) -> Delivery;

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

    /// An event the peer published on `topic_hash`, sent because a
    /// subscription of this end's asked for the topic and after the peer
    /// evaluated that subscription's conditions. `event_seq` counts the
    /// events the peer has published on the topic for this subscriber,
    /// sent or not: one that skips sequences says that many were not sent
    /// (this end was not reading). Which subscriptions the event is for is
    /// the subscriber's to say: it holds them.
    ///
    /// `sender_clearance` is the level the peer published the event at,
    /// never above the session's (`topics::Publisher::publish`): what an
    /// application that carries the event on to others publishes it at
    /// (`topics::Topics::relay`).
    ///
    /// # Errors
    ///
    /// [`Refused`] when the application does not take it.
    fn on_publish(
        &self,
        info: &ConnectionInfo,
        topic_hash: &[u8; 32],
        event_seq: u32,
        sender_clearance: Clearance,
        payload: Bytes,
    ) -> Delivery;

    /// The peer registered our subscription `subscription_id`
    /// (SUBSCRIBE_ACK): `topics` yields the topics it has there, each
    /// once. Events on them follow.
    fn on_subscribed(
        &self,
        info: &ConnectionInfo,
        subscription_id: uuid::Uuid,
        topics: &mut dyn Iterator<Item = [u8; 32]>,
    );

    /// The peer did not register our subscription `subscription_id`
    /// (SUBSCRIBE_DENY), for `reason`. The session is unaffected.
    fn on_subscription_refused(
        &self,
        info: &ConnectionInfo,
        subscription_id: uuid::Uuid,
        reason: FailureCode,
    );

    /// The peer ended what our UNSUBSCRIBE of `subscription_id` named
    /// (UNSUBSCRIBE_ACK): no event it published before this is still to
    /// come for it.
    fn on_unsubscribed(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid);

    /// The peer's application answered the request this end sent as
    /// `correlation_id` (DATAGRAM_REPLY). The session has held the answer
    /// to its record of what this end sent: it is to a request sent on
    /// this session, and the first answer to it.
    fn on_reply(
        &self,
        info: &ConnectionInfo,
        message_id: uuid::Uuid,
        correlation_id: uuid::Uuid,
        status_phase: u32,
        payload: Bytes,
    );

    /// The peer refused the datagram `rejected_message_id` of ours: its
    /// transport or its application did not take it (CHANNEL_NACK); or it
    /// was a request its application took and did not answer
    /// (DATAGRAM_REJECT): rejected with the application's reason, let go
    /// of (`FailureCode::RequestUnanswered`), or unanswered at the reply
    /// time this end stated (`FailureCode::ReplyTimeout`). A request is
    /// answered once, by a reply or by this.
    fn on_reject(
        &self,
        info: &ConnectionInfo,
        rejected_message_id: uuid::Uuid,
        reason_code: FailureCode,
        detail: &str,
    );

    /// An inbound bulk transfer (the peer's, on `stream_id`) completed: every
    /// chunk its sender announced is in, each of its exact length, and
    /// their digests prove the announced content hash. Called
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
    /// chunks do not prove it, a chunk was refused, it was reset or
    /// abandoned, or it was interrupted and not kept or not continued in
    /// time; the chunks given for it are not the transfer. Called after
    /// `on_bulk_chunk` has returned for every chunk of it that was given,
    /// and once.
    fn on_bulk_failed(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        reason: &str,
    );

    /// An inbound bulk transfer (the peer's, on `stream_id`) was
    /// interrupted, by its sender stopping or by the session ending, and
    /// is kept for its sender to continue (`stream::resume`): `held` is
    /// what was given of it and for how long it is kept. Not an end. An
    /// application that wants the transfer keeps the chunks it was given,
    /// under `transfer_id`: the transfer's next chunk, when its sender
    /// continues it, is the one after the last given, on whichever stream
    /// and session it is continued. Its end comes once, later
    /// (`on_bulk_complete`, `on_bulk_failed`), to the application of the
    /// session it ends in. Called after `on_bulk_chunk` has returned for
    /// every chunk of it that was given.
    fn on_bulk_suspended(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
    );

    /// The peer continues, on `stream_id` of this session, the transfer
    /// `transfer_id` that an earlier session with it suspended, of which
    /// that session's application was given `held`. A transfer suspended
    /// in this session is continued without asking: its application was
    /// told of the suspension and is told its chunks as they go on.
    ///
    /// `Ok` when the application still holds what it was given: the
    /// transfer is open, and its chunks go on from the one after
    /// `held.chunks`.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it does not (by convention
    /// `FailureCode::TransferIdUnknown`): the transfer is kept no longer,
    /// the peer is told, and sends it anew.
    fn on_bulk_resume(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
    ) -> Delivery;

    /// The peer states what it holds of our outbound transfer
    /// `transfer_id`, stopped on `stream_id` (STREAM_HELD in answer to a
    /// cancel): how much of it, and for how long it keeps it for this end
    /// to continue. Nothing kept (`kept_for_ms` zero) means the transfer
    /// is sent anew.
    fn on_bulk_held(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        held: crate::v4::stream::resume::Held,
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

    /// Our outbound bulk transfer `transfer_id` on `stream_id` was refused
    /// by the peer (STREAM_NACK) with `reason_code` at chunk `chunk_index`.
    /// Stream numbers are reused: the refusal is of the transfer it names,
    /// which may have ended before it arrived, and not of whatever
    /// transfer the stream carries now. `transfer_id` is `None` only for
    /// the refusal of a chunk the peer had no transfer open for, which is
    /// of the transfer being sent on the stream.
    fn on_bulk_refused(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    );

    /// The peer offers the transfer `transfer_id` on `stream_id` by naming
    /// its content (STREAM_REFERENCE): `total_bytes` of content the two
    /// applications know by `content_hash`, an address of their own
    /// choosing that the transport gives no meaning.
    ///
    /// `Ok` when the application holds that content: the transfer is
    /// complete for it, nothing of it is sent, and the peer's send
    /// resolves as delivered. Neither `on_bulk_chunk` nor
    /// `on_bulk_complete` is called for it.
    ///
    /// # Errors
    ///
    /// [`Refused`] when it does not hold the content (by convention
    /// `FailureCode::DedupCacheMiss`) or will not take the offer: the peer
    /// is told, and sends the content in full if it still wants it sent.
    fn on_bulk_reference(
        &self,
        info: &ConnectionInfo,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        content_hash: &[u8; 32],
        total_bytes: u64,
    ) -> Delivery;

    /// The peer withdraws content it offered or sent before
    /// (CHANNEL_REVOKE of a content address): a later reference to
    /// `content_hash` is not to be taken on the strength of what was held
    /// for this peer.
    fn on_content_revoked(&self, info: &ConnectionInfo, content_hash: &[u8; 32]);

    /// A decrypted chunk of the inbound transfer `transfer_id`. Called for
    /// a transfer's chunks in index order, each once, on a task of its
    /// stream's own: while it has not returned, no later chunk or end of
    /// that stream is told, and other streams' are. The transfer's end
    /// follows its last chunk (`on_bulk_complete`, `on_bulk_failed`). A
    /// transfer continued after a suspension (`on_bulk_suspended`) goes
    /// on at the chunk after the last given, and `stream_id` may be
    /// another than before: `transfer_id` is what says whose chunk it is.
    ///
    /// `data` is the chunk's own buffer, the application's from here: one
    /// that keeps the chunk keeps the buffer and copies nothing. The chunk
    /// is held against its sender's credit until the buffer is dropped
    /// (`stream::flow_control`), whether here or later: an application
    /// that holds its chunks holds back the sender of this transfer once
    /// its window is spent, and the session's other transfers only once
    /// the session's is.
    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, chunk_index: u32, data: HeldBuf);

    /// The peer's application took deliveries of ours (requests,
    /// notifications, publishes): `message_ids` yields the message id of
    /// each, in the order they were sent. One acknowledgement may cover
    /// many, or none that was not already answered; a delivery the peer
    /// refused is told by `on_reject` and is never among them. Every
    /// delivery covered is settled whether or not its id is taken from
    /// the iterator.
    fn on_ack(
        &self,
        info: &ConnectionInfo,
        message_ids: &mut dyn Iterator<Item = uuid::Uuid>,
    );

    /// Connection lifecycle state changed.
    fn on_connection_state_change(
        &self,
        info: &ConnectionInfo,
        old_phase: ConnectionPhase,
        new_phase: ConnectionPhase,
    );

    /// The session has ended, and how: called once, by the lane that
    /// judges the end, before the terminal `on_connection_state_change`.
    /// Every call of this end's still awaiting the peer's answer has been
    /// told the same `outcome` by then (`client::SendError::SessionEnded`
    /// and its like), so an application told the end here finds none of
    /// its askers still waiting.
    fn on_session_ended(&self, info: &ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome);

    /// A shared-memory arena slot was published (Tier 2 streaming).
    /// `data` is the slot's content for the duration of the call: where
    /// it lies in the arena, uncopied, when the arena does not check
    /// integrity, and the copy proved against the writer's digest when it
    /// does (`streaming::SlotData`). Bytes still in the arena are the
    /// writing process's to change, so they are copied out
    /// (`SlotData::copy_to`) or read by address, never borrowed as a
    /// slice. The transport returns the slot to its writer (SlotRelease)
    /// when this returns.
    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: SlotData<'_>);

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

/// A shared router is a router: an application whose connections share
/// one router hands each a handle on it (a listener's factory returns
/// `Arc::clone(&router)`), and needs no router of its own making that
/// only passes every callback on.
impl<R: FrameRouter + ?Sized> FrameRouter for Arc<R> {
    fn on_request(&self, info: &ConnectionInfo, request: Request) -> Delivery {
        (**self).on_request(info, request)
    }

    fn on_notify(&self, info: &ConnectionInfo, message_id: uuid::Uuid, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        (**self).on_notify(info, message_id, sender_clearance, payload)
    }

    fn on_publish(&self, info: &ConnectionInfo, topic_hash: &[u8; 32], event_seq: u32, sender_clearance: Clearance, payload: Bytes) -> Delivery {
        (**self).on_publish(info, topic_hash, event_seq, sender_clearance, payload)
    }

    fn on_subscribed(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, topics: &mut dyn Iterator<Item = [u8; 32]>) {
        (**self).on_subscribed(info, subscription_id, topics);
    }

    fn on_subscription_refused(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid, reason: FailureCode) {
        (**self).on_subscription_refused(info, subscription_id, reason);
    }

    fn on_unsubscribed(&self, info: &ConnectionInfo, subscription_id: uuid::Uuid) {
        (**self).on_unsubscribed(info, subscription_id);
    }

    fn on_reply(&self, info: &ConnectionInfo, message_id: uuid::Uuid, correlation_id: uuid::Uuid, status_phase: u32, payload: Bytes) {
        (**self).on_reply(info, message_id, correlation_id, status_phase, payload);
    }

    fn on_reject(&self, info: &ConnectionInfo, rejected_message_id: uuid::Uuid, reason_code: FailureCode, detail: &str) {
        (**self).on_reject(info, rejected_message_id, reason_code, detail);
    }

    fn on_bulk_complete(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        (**self).on_bulk_complete(info, stream_id, transfer_id, total_bytes, total_chunks);
    }

    fn on_bulk_failed(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, reason: &str) {
        (**self).on_bulk_failed(info, stream_id, transfer_id, reason);
    }

    fn on_bulk_suspended(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held) {
        (**self).on_bulk_suspended(info, stream_id, transfer_id, held);
    }

    fn on_bulk_resume(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held) -> Delivery {
        (**self).on_bulk_resume(info, stream_id, transfer_id, held)
    }

    fn on_bulk_held(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, held: crate::v4::stream::resume::Held) {
        (**self).on_bulk_held(info, stream_id, transfer_id, held);
    }

    fn on_bulk_acknowledged(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) {
        (**self).on_bulk_acknowledged(info, stream_id, transfer_id, total_bytes, total_chunks);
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
        (**self).on_bulk_refused(info, stream_id, transfer_id, reason_code, chunk_index, detail);
    }

    fn on_bulk_reference(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, content_hash: &[u8; 32], total_bytes: u64) -> Delivery {
        (**self).on_bulk_reference(info, stream_id, transfer_id, content_hash, total_bytes)
    }

    fn on_content_revoked(&self, info: &ConnectionInfo, content_hash: &[u8; 32]) {
        (**self).on_content_revoked(info, content_hash);
    }

    fn on_bulk_chunk(&self, info: &ConnectionInfo, stream_id: u8, transfer_id: uuid::Uuid, chunk_index: u32, data: HeldBuf) {
        (**self).on_bulk_chunk(info, stream_id, transfer_id, chunk_index, data);
    }

    fn on_ack(&self, info: &ConnectionInfo, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        (**self).on_ack(info, message_ids);
    }

    fn on_connection_state_change(&self, info: &ConnectionInfo, old_phase: ConnectionPhase, new_phase: ConnectionPhase) {
        (**self).on_connection_state_change(info, old_phase, new_phase);
    }

    fn on_session_ended(&self, info: &ConnectionInfo, outcome: &crate::v4::io::read_task::SessionOutcome) {
        (**self).on_session_ended(info, outcome);
    }

    fn on_arena_write(&self, info: &ConnectionInfo, shmref: &SharedMemRef, data: SlotData<'_>) {
        (**self).on_arena_write(info, shmref, data);
    }

    fn on_dmabuf_ref(
        &self,
        info: &ConnectionInfo,
        dmabuf: &crate::v4::streaming::dmabuf::DmaBufRef,
        buffer: std::os::unix::io::OwnedFd,
        fence: Option<std::os::unix::io::OwnedFd>,
    ) {
        (**self).on_dmabuf_ref(info, dmabuf, buffer, fence);
    }
}
