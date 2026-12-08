//! Outbound operations — request/reply, bulk transfer, subscription.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;

use crate::v4::clock::{self, Instant};
use tokio::sync::oneshot;

use crate::v4::bulk::send::{BulkSendError, BulkSender};
use crate::v4::codec::datagram::Body;
use crate::v4::wire::constants::{carries_a_body, BODY_STREAMS, FIRST_BODY_STREAM, MAX_MESSAGE_LEN};
use crate::v4::wire::frame_kind::DatagramKind;
use crate::v4::wire::outbound::{ControlCommand, OutboundFrame, OutboundSender, SendFrameError};
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::failure::FailureCode;

use crate::v4::io::read_task::SessionOutcome;

use super::types::{
    ClientError, SendDelivered, SendError, BulkDelivered, BulkError, ClientPhase, Ended,
    ReplyPayload, ReplySender, RequestReplyError, RotateError, TransferDeadline,
};

/// Which attempt at a transfer a send is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// The transfer's first: from its STREAM_OPEN.
    First,
    /// A later one: from wherever its receiver holds it (STREAM_RESUME).
    Continued,
}

/// How a `send_request` learned the peer's application took its request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taken {
    /// By the acknowledgement of the delivery: an answer may follow.
    Acknowledged,
    /// By the answer itself, which came first: none follows.
    Answered,
}

/// Whoever waits to hear that the peer's application took a request
/// (`send_request`), as [`ReplySender`] is whoever waits for its answer.
type TakenSender = oneshot::Sender<Result<Taken, SendError>>;

/// What a call that sends a request and waits is told when it does not get
/// what it waited for. `send_request` and `request_reply` wait for
/// different things and name their errors apart; the errors say the same
/// things, and the one path both calls take ([`SendState::ask`]) says them
/// through this.
trait AskError: From<BodyNotSent> + From<SendFrameError> + std::fmt::Debug {
    /// The session ended, before the call or while it waited.
    fn session_ended(ended: Ended) -> Self;
    /// The request was to be sent above the session's clearance.
    fn above_clearance(level: Clearance, session: Clearance) -> Self;
    /// What was waited for did not come in the time the caller gave.
    fn timed_out() -> Self;
}

impl AskError for SendError {
    fn session_ended(ended: Ended) -> Self {
        Self::SessionEnded(ended)
    }

    fn above_clearance(level: Clearance, session: Clearance) -> Self {
        Self::AboveClearance { level, session }
    }

    fn timed_out() -> Self {
        Self::AckTimeout
    }
}

impl AskError for RequestReplyError {
    fn session_ended(ended: Ended) -> Self {
        Self::SessionEnded(ended)
    }

    fn above_clearance(level: Clearance, session: Clearance) -> Self {
        Self::AboveClearance { level, session }
    }

    fn timed_out() -> Self {
        Self::Timeout
    }
}

/// Why a waiter was not entered in its table.
#[derive(Debug)]
enum NotEntered {
    /// The table holds a waiter under the key already.
    Occupied,
    /// The session takes no more calls, and ended so if its lanes have
    /// said how.
    SessionEnded(Ended),
}

impl From<NotEntered> for BulkError {
    fn from(not_entered: NotEntered) -> Self {
        match not_entered {
            NotEntered::Occupied => Self::StreamBusy,
            NotEntered::SessionEnded(ended) => Self::SessionEnded(ended),
        }
    }
}

/// Where the receiver's answer to a transfer arrives for whoever sent it.
type TransferAnswer = oneshot::Receiver<Result<BulkDelivered, BulkError>>;

pub(crate) struct BulkWaiter {
    /// The transfer awaited: its STREAM_ACK resolves the waiter, its
    /// STREAM_CANCEL names it.
    pub transfer_id: uuid::Uuid,
    pub tx: oneshot::Sender<Result<BulkDelivered, BulkError>>,
    pub started_at: Instant,
}

/// A waiter's place in its table ([`Calls::enter`]): given up when its
/// asker stops waiting, however it stops (answered, refused, timed out, or
/// its future dropped).
struct Entered<'table, K: Eq + std::hash::Hash, V, Own: Fn(&V) -> bool> {
    table: &'table Mutex<HashMap<K, V>>,
    key: K,
    /// Whether what the table holds under the key is this waiter: a key
    /// that is used again (a stream number) may by then name a later one.
    own: Own,
}

impl<K: Eq + std::hash::Hash, V, Own: Fn(&V) -> bool> Drop for Entered<'_, K, V, Own> {
    fn drop(&mut self) {
        let mut table = self.table.lock();
        if table.get(&self.key).is_some_and(&self.own) {
            table.remove(&self.key);
        }
    }
}

/// A transfer's waiter's place among the session's calls, by its stream
/// number ([`SendState::awaiting_transfer`]): `Own` tells whether the table
/// still holds this transfer there.
type TransferPlace<'table, Own> = Entered<'table, u8, BulkWaiter, Own>;

/// This end's calls the peer has yet to answer, each with whoever waits
/// for its answer: the one record an answer of the peer's is matched
/// against, for a dialler (`IpcClient`) and a listener
/// (`ConnectionHandle`) alike.
///
/// A call enters its waiter here before it is sent (`SendState`); the
/// session's router settles it when the peer's answer names it, and
/// [`Self::session_ended`] releases every waiter left.
pub(crate) struct Calls {
    /// Deliveries awaiting the peer's acknowledgement (`send_request`).
    acks: Mutex<HashMap<uuid::Uuid, TakenSender>>,
    /// Requests awaiting the peer's application's answer (`request_reply`).
    replies: Mutex<HashMap<uuid::Uuid, ReplySender>>,
    /// Transfers awaiting the receiver's answer, by stream.
    bulk: Mutex<HashMap<u8, BulkWaiter>>,
    /// Subscriptions asked of the peer and awaiting its answer, and those
    /// it registered (`IpcClient::subscribe`). A listener's subscriptions
    /// are its router's (`ConnectionHandle::subscribe`) and none is here.
    pub subscribed: Arc<super::subscribe::Subscribed>,
    /// Requests whose asker stopped waiting after they were sent
    /// (`request_reply` at its time, or dropped): an answer that names one
    /// is that call's, and nobody's now. At most `given_up_most` are kept,
    /// the earliest made let go of first; a request's id orders it by when
    /// it was made (`Uuid::now_v7`).
    given_up: Mutex<std::collections::BTreeSet<uuid::Uuid>>,
    /// The most requests the peer holds unanswered at once
    /// (`SessionConfig::max_pending_requests`): no more than that many
    /// given up can still be answered.
    given_up_most: usize,
    /// How the session ended, once its lanes have said: what every waiter
    /// was told, and what a call made after is told. The first reason
    /// given stands.
    ended: Mutex<Ended>,
    /// Whether the session still takes calls. Closed before the tables
    /// are emptied, and looked at under a table's lock by whoever enters
    /// a waiter: a waiter is entered before the end and released by it,
    /// or refused.
    pub phase: Arc<Mutex<ClientPhase>>,
    /// A turn for each body stream (`wire::constants::BODY_STREAMS`): a
    /// message whose body is sent ahead of it waits here while every one
    /// carries another's.
    body_turns: tokio::sync::Semaphore,
    /// Which body streams carry a body of this end's now, a bit each.
    body_streams: Mutex<u16>,
}

/// A body stream taken for one message's body: free again when this
/// drops.
struct BodyStream<'calls> {
    calls: &'calls Calls,
    index: u8,
    _turn: tokio::sync::SemaphorePermit<'calls>,
}

impl BodyStream<'_> {
    fn stream_id(&self) -> u8 {
        FIRST_BODY_STREAM + self.index
    }
}

impl Drop for BodyStream<'_> {
    fn drop(&mut self) {
        *self.calls.body_streams.lock() &= !(1 << self.index);
    }
}

/// Why a message's body, sent ahead of the datagram that names it, did
/// not reach the peer whole: the message is not sent.
#[derive(Debug)]
pub(crate) enum BodyNotSent {
    /// The payload is beyond what any message carries
    /// (`wire::constants::MAX_MESSAGE_LEN`): nothing was sent.
    TooLarge(SendFrameError),
    /// The peer did not take the body, with its reason.
    Refused { reason_code: FailureCode, detail: String },
    /// The peer had not taken it within the time it was given.
    TimedOut,
    /// The session ended under it.
    SessionEnded(Ended),
}

impl From<BodyNotSent> for SendError {
    fn from(not_sent: BodyNotSent) -> Self {
        match not_sent {
            BodyNotSent::TooLarge(error) => Self::NotQueued(error),
            BodyNotSent::Refused { reason_code, detail } => Self::Rejected { reason_code, detail },
            BodyNotSent::TimedOut => Self::AckTimeout,
            BodyNotSent::SessionEnded(ended) => Self::SessionEnded(ended),
        }
    }
}

impl From<BodyNotSent> for RequestReplyError {
    fn from(not_sent: BodyNotSent) -> Self {
        match not_sent {
            BodyNotSent::TooLarge(error) => Self::NotQueued(error),
            BodyNotSent::Refused { reason_code, detail } => Self::Rejected { reason_code, detail },
            BodyNotSent::TimedOut => Self::Timeout,
            BodyNotSent::SessionEnded(ended) => Self::SessionEnded(ended),
        }
    }
}

/// As a frame not queued: a notification, and an answer, have no other
/// way to say why.
impl From<BodyNotSent> for SendFrameError {
    fn from(not_sent: BodyNotSent) -> Self {
        match not_sent {
            BodyNotSent::TooLarge(error) => error,
            // The peer has no room for it now, and may have later.
            BodyNotSent::Refused { .. } | BodyNotSent::TimedOut => Self::Full,
            BodyNotSent::SessionEnded(_) => Self::Closed,
        }
    }
}

/// A message's body the peer holds whole, not yet named by its datagram.
/// Dropped before the datagram is queued (its caller's time passed, its
/// future was dropped, the frame was refused), it tells the peer to hold
/// the body no longer.
pub(crate) struct Named<'send> {
    send: &'send SendState,
    stream_id: u8,
    transfer_id: uuid::Uuid,
    queued: bool,
}

impl Named<'_> {
    /// The transfer the body was sent as: what its datagram names.
    pub(crate) fn transfer_id(&self) -> uuid::Uuid {
        self.transfer_id
    }

    /// The datagram that names the body was queued, or was not (`sent`):
    /// queued, the body is its message's from here.
    pub(crate) fn queued_by<E>(mut self, sent: Result<(), E>) -> Result<(), E> {
        self.queued = sent.is_ok();
        sent
    }
}

impl Drop for Named<'_> {
    fn drop(&mut self) {
        if !self.queued {
            tracing::debug!(transfer_id = %self.transfer_id, "a message's body sent and its datagram not: the peer is told to let go of it");
            self.send.bulk_sender.abandon(self.stream_id, self.transfer_id, FailureCode::NoError);
        }
    }
}

/// A datagram ready to queue, with the body it names when that was sent
/// ahead of it.
struct Carried<'send> {
    frame: OutboundFrame,
    named: Option<Named<'send>>,
}

impl Carried<'_> {
    /// Queue the datagram, waiting for room in the session's send window.
    async fn queue(self, outbound: &OutboundSender) -> Result<(), SendFrameError> {
        let sent = outbound.send_when_room(self.frame).await;
        match self.named {
            Some(named) => named.queued_by(sent),
            None => sent,
        }
    }
}

impl Calls {
    /// No call awaited, on a session in `phase` whose peer holds at most
    /// `unanswered_most` requests unanswered.
    #[must_use]
    pub fn new(phase: Arc<Mutex<ClientPhase>>, unanswered_most: usize) -> Arc<Self> {
        Arc::new(Self {
            acks: Mutex::default(),
            replies: Mutex::default(),
            bulk: Mutex::default(),
            subscribed: Arc::default(),
            given_up: Mutex::default(),
            given_up_most: unanswered_most,
            ended: Mutex::default(),
            phase,
            body_turns: tokio::sync::Semaphore::new(usize::from(BODY_STREAMS)),
            body_streams: Mutex::new(0),
        })
    }

    /// A body stream for one message's body, waited for while every one
    /// is taken.
    async fn body_stream(&self) -> BodyStream<'_> {
        let turn = self.body_turns.acquire().await.expect("a session's body turns are never closed");
        let mut taken = self.body_streams.lock();
        let index = (0..BODY_STREAMS).find(|index| *taken & (1 << index) == 0).expect("a turn is a free stream");
        *taken |= 1 << index;
        BodyStream { calls: self, index, _turn: turn }
    }

    /// How the session ended, if its lanes have said.
    pub fn ended(&self) -> Ended {
        self.ended.lock().clone()
    }

    /// Enter `waiter` in `table` under `key`, for an answer of the peer's
    /// to find: the one way a call comes to await one. What is returned
    /// is the waiter's place, given up when dropped if `own` still says
    /// the table holds this waiter there.
    ///
    /// The look at the key, the look at the session's phase and the entry
    /// are one hold of the table's lock: a session that ended closed its
    /// phase before it emptied the table ([`Self::session_ended`]), so a
    /// waiter is entered before the end and released by it, or refused.
    ///
    /// # Errors
    ///
    /// `Occupied` when the table holds a waiter under `key`;
    /// `SessionEnded` when the session takes no more calls.
    fn enter<'table, K, V, Own>(
        &self,
        table: &'table Mutex<HashMap<K, V>>,
        key: K,
        waiter: V,
        own: Own,
    ) -> Result<Entered<'table, K, V, Own>, NotEntered>
    where
        K: Eq + std::hash::Hash + Copy,
        Own: Fn(&V) -> bool,
    {
        let mut pending = table.lock();
        if pending.contains_key(&key) {
            return Err(NotEntered::Occupied);
        }
        if !self.phase.lock().can_send() {
            return Err(NotEntered::SessionEnded(self.ended()));
        }
        pending.insert(key, waiter);
        drop(pending);
        Ok(Entered { table, key, own })
    }

    /// The asker of `request` stopped waiting after the request was sent:
    /// its answer, if one comes, is recognised and reaches nobody.
    fn gave_up(&self, request: uuid::Uuid) {
        if self.given_up_most == 0 {
            return;
        }
        let mut given_up = self.given_up.lock();
        given_up.insert(request);
        while given_up.len() > self.given_up_most {
            given_up.pop_first();
        }
    }

    /// Whether `request` is one its asker gave up on; it is one no longer.
    fn was_given_up(&self, request: uuid::Uuid) -> bool {
        self.given_up.lock().remove(&request)
    }

    /// The peer acknowledged the deliveries `message_ids` names.
    pub fn acknowledged(&self, message_ids: &mut dyn Iterator<Item = uuid::Uuid>) {
        let mut acks = self.acks.lock();
        for id in message_ids {
            if let Some(waiter) = acks.remove(&id) {
                // An asker that stopped waiting has no use for it.
                let _ = waiter.send(Ok(Taken::Acknowledged));
            }
        }
    }

    /// The peer's application answered the request `request`: whether the
    /// answer is a call's of this end's. A `request_reply` waiting for it
    /// now has it; one that gave up, and a `send_request`, which awaits
    /// only that its request was taken, have no use for its content, and
    /// to a `send_request` still waiting it is also that the request was
    /// taken.
    pub fn answered(&self, request: uuid::Uuid, status_phase: u32, payload: &bytes::Bytes) -> bool {
        if let Some(asker) = self.replies.lock().remove(&request) {
            let _ = asker.send(Ok(ReplyPayload { payload: payload.clone(), status_phase }));
            return true;
        }
        if self.was_given_up(request) {
            tracing::debug!(%request, "an answer to a request its asker gave up on: dropped");
            return true;
        }
        if let Some(waiter) = self.acks.lock().remove(&request) {
            let _ = waiter.send(Ok(Taken::Answered));
            return true;
        }
        false
    }

    /// The peer refused the message `message`, or its application rejected
    /// it after taking it: whether a call waited on it and now has the
    /// refusal.
    pub fn rejected(&self, message: uuid::Uuid, reason_code: FailureCode, detail: &str) -> bool {
        if let Some(asker) = self.replies.lock().remove(&message) {
            // The peer's session saying the request went unanswered at the
            // time this call stated is the call's own timeout, by the
            // other clock: one fact, told under one name.
            let unanswered = match reason_code {
                FailureCode::ReplyTimeout => RequestReplyError::Timeout,
                _ => RequestReplyError::Rejected { reason_code, detail: detail.to_owned() },
            };
            let _ = asker.send(Err(unanswered));
            return true;
        }
        if self.was_given_up(message) {
            tracing::debug!(request = %message, ?reason_code, "a refusal of a request its asker gave up on: dropped");
            return true;
        }
        if let Some(waiter) = self.acks.lock().remove(&message) {
            let _ = waiter.send(Err(SendError::Rejected { reason_code, detail: detail.to_owned() }));
            return true;
        }
        false
    }

    /// The peer acknowledged the transfer `transfer_id` on `stream_id`:
    /// whether a send waited for that transfer and now has it delivered.
    pub fn transfer_acknowledged(&self, stream_id: u8, transfer_id: uuid::Uuid, total_bytes: u64, total_chunks: u32) -> bool {
        let mut bulk = self.bulk.lock();
        let awaited = bulk.get(&stream_id).is_some_and(|waiter| waiter.transfer_id == transfer_id);
        let Some(waiter) = awaited.then(|| bulk.remove(&stream_id)).flatten() else { return false };
        let _ = waiter.tx.send(Ok(BulkDelivered {
            bytes_transferred: total_bytes,
            duration: clock::now().saturating_duration_since(waiter.started_at),
            chunks: u64::from(total_chunks),
        }));
        true
    }

    /// The peer refused a transfer on `stream_id` (`transfer_id` when the
    /// refusal names one): whether a send waited for that transfer and now
    /// has the peer's reason.
    pub fn transfer_refused(
        &self,
        stream_id: u8,
        transfer_id: Option<uuid::Uuid>,
        reason_code: FailureCode,
        chunk_index: u32,
        detail: &str,
    ) -> bool {
        let mut bulk = self.bulk.lock();
        let awaited = bulk.get(&stream_id).is_some_and(|waiter| transfer_id.is_none_or(|refused| waiter.transfer_id == refused));
        let Some(waiter) = awaited.then(|| bulk.remove(&stream_id)).flatten() else { return false };
        let _ = waiter.tx.send(Err(BulkError::PeerRejected { reason_code, chunk_index, detail: detail.to_owned() }));
        true
    }

    /// The session has ended as `outcome`: no answer is coming. The phase
    /// is closed and the reason kept first, then each table emptied under
    /// its lock: every asker is told the session ended and how, in place
    /// of waiting out its own time, and a call made after is told the
    /// same before anything is sent.
    pub fn session_ended(&self, outcome: &SessionOutcome) {
        *self.phase.lock() = ClientPhase::Closed;
        let ended = Some(self.ended.lock().get_or_insert_with(|| outcome.clone()).clone());
        for (_, waiter) in self.acks.lock().drain() {
            let _ = waiter.send(Err(SendError::SessionEnded(ended.clone())));
        }
        for (_, asker) in self.replies.lock().drain() {
            let _ = asker.send(Err(RequestReplyError::SessionEnded(ended.clone())));
        }
        for (_, waiter) in self.bulk.lock().drain() {
            let _ = waiter.tx.send(Err(BulkError::SessionEnded(ended.clone())));
        }
        self.subscribed.session_ended(outcome);
        self.given_up.lock().clear();
    }
}

/// A request sent whose answer may yet come with nobody to take it:
/// recorded as such when dropped with `ended` unset. A `request_reply`
/// sets it when its wait ended (answered, refused, or the session ended),
/// so that only one given up on is recorded (the asker's time passed, or
/// its future was dropped). A `send_request` sets it only when no answer
/// can come (refused, or the session ended): it awaits none.
struct Awaiting<'calls> {
    calls: &'calls Calls,
    request: uuid::Uuid,
    ended: bool,
}

impl Drop for Awaiting<'_> {
    fn drop(&mut self) {
        if !self.ended {
            self.calls.gave_up(self.request);
        }
    }
}

pub(crate) struct SendState {
    pub outbound_tx: OutboundSender,
    pub command_tx: tokio::sync::mpsc::Sender<ControlCommand>,
    pub bulk_sender: BulkSender,
    /// The session's calls awaiting their answers.
    pub calls: Arc<Calls>,
    pub agreed_clearance: Clearance,
    /// How long the session's end is given once this end has said GOODBYE
    /// (`config::Deadlines::drain`): what the peer is told, and what the
    /// client waits before it forces the close.
    pub drain: Duration,
    /// What a transfer sent with no deadline of its caller's is given
    /// (`config::Deadlines::transfer`).
    pub transfer: crate::v4::config::TransferPace,
}

impl SendState {
    /// A transfer's error for a session that has ended, with how it ended
    /// when its lanes have said.
    fn ended(&self) -> BulkError {
        BulkError::SessionEnded(self.calls.ended())
    }

    /// The clearance a message is sent at: `level`, which the peer's
    /// application is given with it, when the session agreed it.
    ///
    /// # Errors
    ///
    /// The session's clearance, for a level above it: nothing is sent at
    /// a level the peer was not admitted to.
    fn at(&self, level: Clearance) -> Result<Clearance, Clearance> {
        if level > self.agreed_clearance { Err(self.agreed_clearance) } else { Ok(level) }
    }

    /// Send `payload`, too large for the frame of the `kind` of datagram
    /// it is the payload of, ahead of that datagram: as a transfer of one
    /// chunk on a body stream, awaited to the peer's acknowledgement
    /// within `deadline`. What is returned is the body as the peer now
    /// holds it, for the datagram to name.
    ///
    /// The payload is copied once here (the caller lends it; the transfer
    /// shares what it sends with its workers), into a buffer scrubbed
    /// when the transfer lets go of it.
    ///
    /// # Errors
    ///
    /// [`BodyNotSent`]: `TooLarge` before anything is sent, for a payload
    /// beyond `MAX_MESSAGE_LEN`.
    pub(crate) async fn body(
        &self,
        kind: crate::v4::wire::frame_kind::DatagramKind,
        payload: &[u8],
        deadline: TransferDeadline,
    ) -> Result<Named<'_>, BodyNotSent> {
        let too_large = || {
            BodyNotSent::TooLarge(SendFrameError::TooLarge {
                frame: crate::v4::wire::frame_kind::FrameType::Datagram(kind),
                body_len: payload.len(),
                max: MAX_MESSAGE_LEN,
            })
        };
        if u32::try_from(payload.len()).map_or(true, |len| len > MAX_MESSAGE_LEN) {
            return Err(too_large());
        }
        let stream = self.calls.body_stream().await;
        let (stream_id, transfer_id) = (stream.stream_id(), uuid::Uuid::now_v7());
        let content = bytes::Bytes::from_owner(zeroize::Zeroizing::new(payload.to_vec()));
        tracing::debug!(stream_id, %transfer_id, ?kind, bytes = payload.len(), "a message's body sent ahead of it");
        match self.transfer(stream_id, transfer_id, content, deadline, Attempt::First).await {
            Ok(_) => Ok(Named { send: self, stream_id, transfer_id, queued: false }),
            Err(BulkError::PeerRejected { reason_code, detail, .. }) => Err(BodyNotSent::Refused { reason_code, detail }),
            Err(BulkError::AckTimeout { .. } | BulkError::DispatchTimeout) => Err(BodyNotSent::TimedOut),
            Err(BulkError::PayloadTooLarge { .. }) => Err(too_large()),
            Err(BulkError::SessionEnded(ended)) => Err(BodyNotSent::SessionEnded(ended)),
            // No other end is a body's: its stream is this session's own,
            // which no application call cancels, continues or shares.
            Err(other) => {
                tracing::error!(stream_id, %transfer_id, error = %other, "a message's body ended as no body does");
                Err(BodyNotSent::SessionEnded(self.calls.ended()))
            }
        }
    }

    /// The datagram of `kind` that `build` makes of `payload`: carrying
    /// it, when it fits the frame, or naming the transfer it was first
    /// sent in ([`Self::body`], within `deadline`).
    async fn carried(
        &self,
        kind: crate::v4::wire::frame_kind::DatagramKind,
        payload: &[u8],
        deadline: impl Into<TransferDeadline>,
        build: impl Fn(Body<'_>) -> OutboundFrame,
    ) -> Result<Carried<'_>, BodyNotSent> {
        if payload.len() <= build(Body::Inline(&[])).inline_room() {
            return Ok(Carried { frame: build(Body::Inline(payload)), named: None });
        }
        let named = self.body(kind, payload, deadline.into()).await?;
        Ok(Carried { frame: build(Body::Transfer(named.transfer_id())), named: Some(named) })
    }

    /// Await the receiver's answer to the transfer `transfer_id` on
    /// `stream_id`: its waiter's place among the session's calls
    /// ([`Calls::enter`]; a stream number is used again, so the place is
    /// this transfer's only while the table holds this transfer there),
    /// and where the answer arrives.
    ///
    /// # Errors
    ///
    /// `StreamBusy` when a transfer is awaited on the stream already;
    /// `SessionEnded` when the session takes no more calls.
    fn awaiting_transfer(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
    ) -> Result<(TransferPlace<'_, impl Fn(&BulkWaiter) -> bool>, TransferAnswer), BulkError> {
        let (tx, answered) = oneshot::channel();
        let waiter = BulkWaiter { transfer_id, tx, started_at: clock::now() };
        let own = move |held: &BulkWaiter| held.transfer_id == transfer_id;
        let entered = self.calls.enter(&self.calls.bulk, stream_id, waiter, own).inspect_err(|not_entered| {
            tracing::error!(stream_id, %transfer_id, ?not_entered, "transfer: not awaited");
        })?;
        Ok((entered, answered))
    }

    /// An application's transfer is not sent on a stream that carries
    /// message bodies.
    fn not_reserved(stream_id: u8) -> Result<(), BulkError> {
        if carries_a_body(stream_id) { Err(BulkError::StreamReserved { stream_id }) } else { Ok(()) }
    }

    /// Send the peer the request `payload` at `level` and wait up to
    /// `within` for what `table` awaits of it: the one path of every call
    /// that sends a request and waits (`call`, for its messages).
    ///
    /// `within` covers the whole of it: a payload beyond a frame sent
    /// ahead as its body, the wait for room in the session's outbound
    /// queue, and the wait for what the peer says. It is also the reply
    /// time the request states to the peer.
    ///
    /// `answer_is_nobodys` says, of what the call was told, whether the
    /// peer's answer to the request may still come with nobody to take it
    /// (the call waited only for the request to be taken): the request is
    /// then recorded as given up on, so that answer is recognised and
    /// reaches nobody. A call whose time passes, or whose future is
    /// dropped, after its request was sent is recorded the same way.
    async fn ask<A, E: AskError>(
        &self,
        call: &'static str,
        table: &Mutex<HashMap<uuid::Uuid, oneshot::Sender<Result<A, E>>>>,
        payload: &[u8],
        level: Clearance,
        within: Duration,
        answer_is_nobodys: impl FnOnce(&Result<A, E>) -> bool,
    ) -> Result<A, E> {
        if !self.calls.phase.lock().can_send() {
            return Err(E::session_ended(self.calls.ended()));
        }
        let level = self.at(level).map_err(|session| E::above_clearance(level, session))?;

        let message_id = uuid::Uuid::now_v7();
        tracing::debug!(call, %message_id, payload_len = payload.len(), ?within, "request: entered");

        let (tell, told) = oneshot::channel();
        let _entered = self.calls.enter(table, message_id, tell, |_: &oneshot::Sender<Result<A, E>>| true).map_err(|not_entered| {
            match not_entered {
                NotEntered::SessionEnded(ended) => E::session_ended(ended),
                NotEntered::Occupied => unreachable!("request {message_id} was made for this call and is awaited by no other"),
            }
        })?;

        let waited = tokio::time::timeout(within, async {
            let request = |body: Body<'_>| OutboundFrame::request(message_id, within, level, body);
            let carried = self.carried(DatagramKind::Request, payload, within, request).await?;
            carried.queue(&self.outbound_tx).await?;
            tracing::debug!(call, %message_id, "request: queued");
            // Sent: from here an answer may come, awaited or not.
            let mut awaiting = Awaiting { calls: &self.calls, request: message_id, ended: false };
            // A waiter let go of unanswered was let go of by the session's
            // end.
            let told = told.await.unwrap_or_else(|_| Err(E::session_ended(self.calls.ended())));
            awaiting.ended = !answer_is_nobodys(&told);
            told
        })
        .await;

        let ended = waited.unwrap_or_else(|_| Err(E::timed_out()));
        if let Err(error) = &ended {
            tracing::error!(call, %message_id, ?error, "request: not sent, refused, or not answered in time");
        }
        ended
    }

    /// Send the peer the request `payload` and wait up to `ack_timeout`
    /// for its application to take it ([`Self::ask`]). The call awaits no
    /// answer: one that follows the request's acknowledgement is nobody's.
    /// A request the peer answers before it acknowledges is taken by that
    /// answer (`Taken::Answered`), and none follows.
    pub async fn send_request(
        &self,
        payload: &[u8],
        level: Clearance,
        ack_timeout: Duration,
    ) -> Result<SendDelivered, SendError> {
        let acknowledged = |told: &Result<Taken, SendError>| matches!(told, Ok(Taken::Acknowledged));
        self.ask("send_request", &self.calls.acks, payload, level, ack_timeout, acknowledged).await.map(|_taken| SendDelivered)
    }

    /// Ask the peer `payload` and wait up to `reply_timeout` for its
    /// application's answer ([`Self::ask`]).
    pub async fn request_reply(
        &self,
        payload: &[u8],
        level: Clearance,
        reply_timeout: Duration,
    ) -> Result<ReplyPayload, RequestReplyError> {
        self.ask("request_reply", &self.calls.replies, payload, level, reply_timeout, |_| false).await
    }

    pub async fn send_notify(&self, payload: &[u8], level: Clearance) -> Result<(), ClientError> {
        let level = self.at(level).map_err(|session| ClientError::AboveClearance { level, session })?;
        let message_id = uuid::Uuid::now_v7();
        tracing::debug!(
            %message_id,
            payload_len = payload.len(),
            "send_notify: entered"
        );
        // A payload beyond a frame is sent ahead as its body, within the
        // time the session gives a transfer of its size.
        let notify = |body: Body<'_>| OutboundFrame::notify(message_id, level, body);
        let result = match self.carried(DatagramKind::Notify, payload, TransferDeadline::ForItsSize, notify).await {
            Ok(carried) => carried.queue(&self.outbound_tx).await,
            Err(not_sent) => Err(SendFrameError::from(not_sent)),
        };
        if let Err(error) = &result {
            tracing::error!(%message_id, %error, "send_notify: not queued");
        } else {
            tracing::debug!(%message_id, "send_notify: sent");
        }
        result.map_err(ClientError::from)
    }

    /// Send `payload` as the transfer `transfer_id` on `stream_id`, from
    /// its first chunk, and await the receiver's acknowledgement.
    pub async fn send_bulk(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: TransferDeadline,
    ) -> Result<BulkDelivered, BulkError> {
        Self::not_reserved(stream_id)?;
        self.transfer(stream_id, transfer_id, payload, deadline, Attempt::First).await
    }

    /// Continue the interrupted transfer `transfer_id` of `payload` on
    /// `stream_id` from wherever its receiver holds it
    /// (`BulkSender::resume`), and await the acknowledgement of the whole.
    pub async fn resume_bulk(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: TransferDeadline,
    ) -> Result<BulkDelivered, BulkError> {
        Self::not_reserved(stream_id)?;
        self.transfer(stream_id, transfer_id, payload, deadline, Attempt::Continued).await
    }

    /// One attempt at the transfer `transfer_id`
    /// ([`Self::dispatched_and_answered`]). An attempt its asker gives up
    /// on while the receiver may still be taking it (this future dropped,
    /// or the receiver's answer not come within the deadline) is
    /// cancelled, here and nowhere else: nothing more of it is sent, and
    /// its receiver is told.
    async fn transfer(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: TransferDeadline,
        attempt: Attempt,
    ) -> Result<BulkDelivered, BulkError> {
        struct GivenUp<'send> {
            sender: &'send BulkSender,
            stream_id: u8,
            transfer_id: uuid::Uuid,
            ended: bool,
        }
        impl Drop for GivenUp<'_> {
            fn drop(&mut self) {
                if !self.ended {
                    self.sender.cancel(self.stream_id, self.transfer_id);
                }
            }
        }

        let mut given_up = GivenUp { sender: &self.bulk_sender, stream_id, transfer_id, ended: false };
        let ended = self.dispatched_and_answered(stream_id, transfer_id, payload, deadline, attempt).await;
        // Unanswered at its deadline, it has no end of its own: the guard
        // cancels it. Every other return is the transfer's end.
        given_up.ended = !matches!(ended, Err(BulkError::AckTimeout { .. }));
        ended
    }

    /// One attempt at the transfer `transfer_id`: its dispatch, then the
    /// wait for the receiver's answer to the transfer.
    async fn dispatched_and_answered(
        &self,
        stream_id: u8,
        transfer_id: uuid::Uuid,
        payload: bytes::Bytes,
        deadline: TransferDeadline,
        attempt: Attempt,
    ) -> Result<BulkDelivered, BulkError> {
        let payload_len = payload.len();
        let ack_timeout = match deadline {
            TransferDeadline::Within(within) => within,
            TransferDeadline::ForItsSize => self.transfer.deadline_for(u64::try_from(payload_len).unwrap_or(u64::MAX)),
        };
        tracing::debug!(
            stream_id,
            payload_len,
            timeout_secs = ack_timeout.as_secs(),
            "send_bulk: entered"
        );

        let phase = *self.calls.phase.lock();
        if !phase.can_send() {
            tracing::error!(stream_id, ?phase, "send_bulk: phase not sendable");
            return Err(self.ended());
        }
        tracing::debug!(stream_id, ?phase, "send_bulk: phase OK");

        let (_entered, result_rx) = self.awaiting_transfer(stream_id, transfer_id)?;
        tracing::debug!(stream_id, "send_bulk: waiter registered");

        // The caller's timeout covers the whole of it: the dispatch, which
        // waits on the receiver's credit and this end's buffers, and the
        // wait for the acknowledgement.
        let deadline = clock::timer_at(clock::now() + ack_timeout);
        tracing::debug!(stream_id, %transfer_id, ?attempt, "send_bulk: dispatching");
        let dispatch = async {
            match attempt {
                Attempt::First => self.bulk_sender.send(stream_id, transfer_id, payload, self.agreed_clearance).await,
                Attempt::Continued => self.bulk_sender.resume(stream_id, transfer_id, payload).await,
            }
        };
        let dispatched = tokio::time::timeout_at(deadline, dispatch).await;
        let chunk_count = match dispatched {
            // The send is dropped with its deadline, which cancels the
            // transfer and tells the receiver.
            Err(_) => {
                tracing::error!(stream_id, timeout_secs = ack_timeout.as_secs(), "send_bulk: not dispatched within the deadline");
                return Err(BulkError::DispatchTimeout);
            }
            Ok(Ok(count)) => {
                tracing::debug!(stream_id, chunk_count = count, "send_bulk: bulk_sender.send() returned OK");
                count
            }
            // Stopped by `cancel_bulk` or the peer's STREAM_NACK, either of
            // which resolved the waiter with its reason.
            Ok(Err(BulkSendError::Stopped)) => {
                return match result_rx.await {
                    Ok(Err(reason)) => Err(reason),
                    // Not dispatched in full, so it cannot have completed.
                    Ok(Ok(_)) => Err(BulkError::Cancelled),
                    Err(_) => Err(self.ended()),
                };
            }
            Ok(Err(e)) => {
                tracing::error!(stream_id, error = ?e, "send_bulk: bulk_sender.send() failed");
                return Err(match e {
                    BulkSendError::PayloadTooLarge { bytes } => BulkError::PayloadTooLarge { bytes },
                    BulkSendError::ResumeRefused(reason_code) => BulkError::ResumeRefused { reason_code },
                    BulkSendError::ConnectionLost | BulkSendError::Stopped => self.ended(),
                });
            }
        };

        tracing::debug!(stream_id, chunk_count, timeout_secs = ack_timeout.as_secs(), "send_bulk: awaiting STREAM_ACK");
        match tokio::time::timeout_at(deadline, result_rx).await {
            Ok(Ok(result)) => {
                tracing::debug!(stream_id, "send_bulk: ACK received");
                result
            }
            Ok(Err(_)) => {
                tracing::error!(stream_id, "send_bulk: pending_bulk oneshot closed — connection lost");
                Err(self.ended())
            }
            Err(_) => {
                tracing::error!(stream_id, chunk_count, timeout_secs = ack_timeout.as_secs(),
                    "send_bulk: ACK TIMEOUT — the receiver did not answer the transfer");
                // Given up on: `transfer` cancels it.
                Err(BulkError::AckTimeout {
                    bytes_sent: u64::try_from(payload_len).unwrap_or(u64::MAX),
                    chunks_sent: u64::from(chunk_count),
                })
            }
        }
    }

    /// Offer a transfer on `stream_id` by naming its content
    /// (`BulkSender::refer`) and await the receiver's answer: delivered,
    /// with nothing sent, when its application holds the content;
    /// `PeerRejected`, with its application's code, when it does not.
    pub async fn send_bulk_reference(
        &self,
        stream_id: u8,
        content_hash: [u8; 32],
        total_bytes: u64,
        ack_timeout: Duration,
    ) -> Result<BulkDelivered, BulkError> {
        Self::not_reserved(stream_id)?;
        if !self.calls.phase.lock().can_send() {
            return Err(self.ended());
        }
        let transfer_id = uuid::Uuid::now_v7();
        let (_entered, result_rx) = self.awaiting_transfer(stream_id, transfer_id)?;
        let answered = tokio::time::timeout(ack_timeout, async {
            self.bulk_sender
                .refer(stream_id, transfer_id, content_hash, total_bytes, self.agreed_clearance)
                .await
                .map_err(|_| self.ended())?;
            result_rx.await.unwrap_or_else(|_| Err(self.ended()))
        })
        .await;
        // Unanswered in time: nothing of it was sent, so there is nothing
        // to cancel.
        answered.unwrap_or(Err(BulkError::AckTimeout { bytes_sent: 0, chunks_sent: 0 }))
    }

    /// Cancel this end's transfer on `stream_id`, if one is awaited: its
    /// `send_bulk` returns `Cancelled`. Never waits.
    pub fn cancel_bulk(&self, stream_id: u8) {
        tracing::debug!(stream_id, "cancel_bulk: entered");
        // A message's body is its message's to give up, not a transfer
        // an application named.
        if carries_a_body(stream_id) {
            return;
        }
        let waiter = self.calls.bulk.lock().remove(&stream_id);
        if let Some(waiter) = waiter {
            tracing::debug!(stream_id, transfer_id = %waiter.transfer_id, "cancel_bulk: waiter found, cancelling its transfer");
            self.bulk_sender.cancel(stream_id, waiter.transfer_id);
            let _ = waiter.tx.send(Err(BulkError::Cancelled));
            tracing::debug!(stream_id, "cancel_bulk: cancel sent, waiter resolved");
        } else {
            tracing::debug!(stream_id, "cancel_bulk: no waiter — nothing to cancel");
        }
    }

    /// End this end's transfer `transfer_id` for good, for `reason`
    /// (`BulkSender::abandon`): awaited on `stream_id`, its `send_bulk`
    /// returns `Cancelled`; suspended at the receiver, it is kept there
    /// no longer. Never waits.
    pub fn abandon_bulk(&self, stream_id: u8, transfer_id: uuid::Uuid, reason: FailureCode) {
        if carries_a_body(stream_id) {
            return;
        }
        let waiter = {
            let mut pending = self.calls.bulk.lock();
            let awaited = pending.get(&stream_id).is_some_and(|waiter| waiter.transfer_id == transfer_id);
            awaited.then(|| pending.remove(&stream_id)).flatten()
        };
        self.bulk_sender.abandon(stream_id, transfer_id, reason);
        if let Some(waiter) = waiter {
            let _ = waiter.tx.send(Err(BulkError::Cancelled));
        }
    }

    pub async fn rotate_keys(&self) -> Result<(), RotateError> {
        let ended = || RotateError::SessionEnded(self.calls.ended());
        if !self.calls.phase.lock().can_send() {
            return Err(ended());
        }
        let (done, rotated) = oneshot::channel();
        self.command_tx.send(ControlCommand::Rotate { done }).await.map_err(|_| ended())?;
        // The Control lane holds `done` until the rotation ends, and lets
        // go of it only with the session.
        rotated.await.map_err(|_| ended())?.map_err(RotateError::Refused)
    }

    pub(crate) async fn send_goodbye(&self) -> Result<(), ClientError> {
        tracing::debug!("send_goodbye: entered");
        let goodbye = OutboundFrame::goodbye(FailureCode::NoError, self.drain);
        let result = self.outbound_tx.send_when_room(goodbye).await;
        if let Err(error) = &result {
            tracing::error!(%error, "send_goodbye: not queued");
        } else {
            tracing::debug!("send_goodbye: GOODBYE sent");
        }
        result.map_err(ClientError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calls(given_up_most: usize) -> Arc<Calls> {
        Calls::new(Arc::new(Mutex::new(ClientPhase::Ready)), given_up_most)
    }

    fn answered(calls: &Calls, request: uuid::Uuid) -> bool {
        calls.answered(request, 0, &bytes::Bytes::new())
    }

    #[test]
    fn an_answer_to_a_request_given_up_on_is_that_calls_once_and_reaches_nobody() {
        let calls = calls(4);
        let (replied, refused) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        calls.gave_up(replied);
        calls.gave_up(refused);

        assert!(answered(&calls, replied), "the call's own answer, though its asker is gone");
        assert!(!answered(&calls, replied), "a second answer is no call's");
        assert!(calls.rejected(refused, FailureCode::RouteDenied, ""));
        assert!(!calls.rejected(refused, FailureCode::RouteDenied, ""));
        assert!(!answered(&calls, uuid::Uuid::from_u128(3)), "a request never given up on");
    }

    #[test]
    fn requests_given_up_on_are_kept_to_a_bound_and_the_earliest_made_go_first() {
        let calls = calls(2);
        let [first, second, third] = [1, 2, 3].map(uuid::Uuid::from_u128);
        // Given up on in another order than they were made in.
        calls.gave_up(second);
        calls.gave_up(third);
        calls.gave_up(first);

        assert!(!answered(&calls, first), "the earliest made was let go of");
        assert!(answered(&calls, second));
        assert!(answered(&calls, third));
    }

    #[test]
    fn a_session_that_ended_keeps_nothing_given_up_on() {
        let calls = calls(4);
        let request = uuid::Uuid::from_u128(1);
        calls.gave_up(request);
        calls.session_ended(&SessionOutcome::ConnectionLost);
        assert!(!answered(&calls, request));
    }

    #[test]
    fn every_waiter_is_told_how_the_session_ended_and_so_is_a_call_made_after() {
        let calls = calls(4);
        let (ack_tx, mut ack_rx) = oneshot::channel();
        let (reply_tx, mut reply_rx) = oneshot::channel();
        let (bulk_tx, mut bulk_rx) = oneshot::channel();
        calls.acks.lock().insert(uuid::Uuid::from_u128(1), ack_tx);
        calls.replies.lock().insert(uuid::Uuid::from_u128(2), reply_tx);
        calls.bulk.lock().insert(3, BulkWaiter { transfer_id: uuid::Uuid::from_u128(3), tx: bulk_tx, started_at: clock::now() });
        assert!(calls.ended().is_none());

        calls.session_ended(&SessionOutcome::RotationTimeout);
        // The first reason stands.
        calls.session_ended(&SessionOutcome::ConnectionLost);

        assert!(matches!(ack_rx.try_recv(), Ok(Err(SendError::SessionEnded(Some(SessionOutcome::RotationTimeout))))));
        assert!(matches!(reply_rx.try_recv(), Ok(Err(RequestReplyError::SessionEnded(Some(SessionOutcome::RotationTimeout))))));
        assert!(matches!(bulk_rx.try_recv(), Ok(Err(BulkError::SessionEnded(Some(SessionOutcome::RotationTimeout))))));
        assert!(matches!(calls.ended(), Some(SessionOutcome::RotationTimeout)), "what a call made after is told");
        assert!(!calls.phase.lock().can_send());
    }
}
