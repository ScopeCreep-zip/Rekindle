//! Subscriptions: what a client has asked its peer to publish to it.
//!
//! [`IpcClient::subscribe`](super::IpcClient::subscribe) asks the peer for
//! topics and returns a [`Subscription`] once the peer has answered. The
//! subscription's events come through it and nowhere else; dropping it
//! unsubscribes; it ends with the session.
//!
//! The peer sends one event to a session however many of the session's
//! subscriptions asked for its topic, so the match of an event to
//! subscriptions is made here ([`Subscribed::published`]), by the end
//! that holds them.
//!
//! An event carries its sequence on its topic for this subscriber, and
//! the publisher counts every event there, sent or not. A subscription
//! tells its application how many it missed before each event it yields
//! ([`Event::missed`]): those the peer could not send (this end was not
//! reading), and those this subscription had no room for
//! (`config::Queues::events`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use parking_lot::Mutex;
use tokio::sync::{mpsc, oneshot};

use crate::v4::codec::CodecError;
use crate::v4::io::read_task::SessionOutcome;
use crate::v4::topics::Topic;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::outbound::{OutboundFrame, OutboundSender, SendFrameError};

/// An event the peer published on a topic a subscription asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The topic's hash (`Topic::hash`).
    pub topic: [u8; 32],
    /// The event's sequence on its topic, as the publisher counts the
    /// events it publishes there for this subscriber.
    pub sequence: u32,
    /// How many events on the topic came between the last this
    /// subscription yielded and this one, and were not yielded.
    pub missed: u32,
    /// The event: a view of its frame's decrypted buffer.
    pub payload: Bytes,
}

/// Why a subscription was not made, or not ended.
#[derive(Debug)]
pub enum SubscribeError {
    /// No topic was named: there is nothing to subscribe to.
    NoTopic,
    /// The request does not fit its frame (a topic name beyond 65 535
    /// bytes); nothing was sent.
    Encode(CodecError),
    /// The request is larger than its lane carries; nothing was sent.
    NotQueued(SendFrameError),
    /// The session ended, before the call or before the peer answered,
    /// and how (`types::Ended`).
    SessionEnded(super::types::Ended),
    /// The peer did not register the subscription, with its reason
    /// (`SubscriptionQuotaExhausted` when it holds as many as it takes).
    Refused(FailureCode),
    /// The peer did not answer within the deadline. What was asked is
    /// withdrawn.
    Timeout,
}

impl std::fmt::Display for SubscribeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoTopic => f.write_str("a subscription names at least one topic"),
            Self::Encode(error) => write!(f, "subscription does not fit its frame: {error}"),
            Self::NotQueued(error) => write!(f, "subscription not sent: {error}"),
            Self::SessionEnded(Some(outcome)) => write!(f, "session ended: {outcome:?}"),
            Self::SessionEnded(None) => f.write_str("session ended"),
            Self::Refused(reason) => write!(f, "the peer refused the subscription ({reason:?})"),
            Self::Timeout => f.write_str("the peer did not answer within the deadline"),
        }
    }
}

impl std::error::Error for SubscribeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Encode(error) => Some(error),
            Self::NotQueued(error) => Some(error),
            Self::NoTopic | Self::SessionEnded(_) | Self::Refused(_) | Self::Timeout => None,
        }
    }
}

impl From<SendFrameError> for SubscribeError {
    fn from(error: SendFrameError) -> Self {
        match error {
            SendFrameError::TooLarge { .. } | SendFrameError::Full => Self::NotQueued(error),
            SendFrameError::Closed => Self::SessionEnded(None),
        }
    }
}

/// What a subscription has heard of one of its topics.
#[derive(Default)]
struct Heard {
    /// The sequence the next event is expected to carry; `None` before the
    /// first, which is expected to carry any.
    next: Option<u32>,
    /// Events on the topic since the last this subscription yielded that
    /// it did not yield.
    missed: u32,
}

impl Heard {
    /// An event with `sequence` arrived: how many were missed before it,
    /// those not sent and those not kept.
    fn arrived(&mut self, sequence: u32) -> u32 {
        let not_sent = self.next.map_or(0, |next| sequence.wrapping_sub(next));
        self.next = Some(sequence.wrapping_add(1));
        self.missed.saturating_add(not_sent)
    }
}

/// A subscription the peer has registered.
struct Active {
    topics: HashMap<[u8; 32], Heard>,
    events: mpsc::Sender<Event>,
}

/// A subscription asked for and not yet answered.
struct Asked {
    events: mpsc::Sender<Event>,
    answered: oneshot::Sender<Result<Vec<[u8; 32]>, SubscribeError>>,
}

#[derive(Default)]
struct Table {
    asked: HashMap<uuid::Uuid, Asked>,
    active: HashMap<uuid::Uuid, Active>,
    /// Who waits for the peer's answer to an UNSUBSCRIBE, by subscription.
    ending: HashMap<uuid::Uuid, oneshot::Sender<()>>,
    /// The session has ended, and how: nothing more is registered.
    ended: Option<SessionOutcome>,
}

/// A client's subscriptions at its peer: the record the peer's answers and
/// events are matched against. The lock is held for a lookup or an
/// update, never across a wait.
#[derive(Default)]
pub(crate) struct Subscribed(Mutex<Table>);

impl Subscribed {
    /// The peer registered `subscription_id` on `topics` (SUBSCRIBE_ACK).
    pub(crate) fn registered(&self, subscription_id: uuid::Uuid, topics: &mut dyn Iterator<Item = [u8; 32]>) {
        let mut table = self.0.lock();
        let Some(asked) = table.asked.remove(&subscription_id) else {
            tracing::debug!(%subscription_id, "client: SUBSCRIBE_ACK for no subscription awaiting it");
            return;
        };
        let topics: Vec<[u8; 32]> = topics.collect();
        let heard = topics.iter().map(|topic| (*topic, Heard::default())).collect();
        // Active before its asker is told, and before the lock is let go:
        // the peer's first event, which follows its answer, finds it.
        table.active.insert(subscription_id, Active { topics: heard, events: asked.events });
        if asked.answered.send(Ok(topics)).is_err() {
            // Its asker gave up, and withdrew it or is about to.
            table.active.remove(&subscription_id);
        }
    }

    /// The peer refused `subscription_id` (SUBSCRIBE_DENY).
    pub(crate) fn refused(&self, subscription_id: uuid::Uuid, reason: FailureCode) {
        let asked = self.0.lock().asked.remove(&subscription_id);
        if let Some(asked) = asked {
            // An asker that gave up has no use for the answer.
            drop(asked.answered.send(Err(SubscribeError::Refused(reason))));
        } else {
            tracing::debug!(%subscription_id, ?reason, "client: SUBSCRIBE_DENY for no subscription awaiting it");
        }
    }

    /// The peer ended what an UNSUBSCRIBE named (UNSUBSCRIBE_ACK).
    pub(crate) fn unsubscribed(&self, subscription_id: uuid::Uuid) {
        if let Some(waiting) = self.0.lock().ending.remove(&subscription_id) {
            // One that stopped waiting has no use for the answer.
            let _ = waiting.send(());
        }
    }

    /// The peer published an event on `topic` with `sequence`: it is
    /// offered to every subscription that has the topic. One with no room
    /// counts it missed.
    pub(crate) fn published(&self, topic: &[u8; 32], sequence: u32, payload: &Bytes) {
        let mut table = self.0.lock();
        for subscription in table.active.values_mut() {
            let Some(heard) = subscription.topics.get_mut(topic) else { continue };
            let missed = heard.arrived(sequence);
            let event = Event { topic: *topic, sequence, missed, payload: payload.clone() };
            heard.missed = match subscription.events.try_send(event) {
                Ok(()) => 0,
                // No room, or its holder is letting it go: not yielded.
                Err(mpsc::error::TrySendError::Full(_) | mpsc::error::TrySendError::Closed(_)) => missed.saturating_add(1),
            };
        }
    }

    /// The session has ended as `outcome`: every subscription asked for
    /// is answered with it, and every active one ends after the events it
    /// holds. The first reason given stands.
    pub(crate) fn session_ended(&self, outcome: &SessionOutcome) {
        let mut table = self.0.lock();
        let ended = table.ended.get_or_insert_with(|| outcome.clone()).clone();
        for (_, asked) in table.asked.drain() {
            // An asker that gave up has no use for the answer.
            drop(asked.answered.send(Err(SubscribeError::SessionEnded(Some(ended.clone())))));
        }
        table.active.clear();
        table.ending.clear();
    }

    /// The error of a call that met the session's end: with how it ended,
    /// when that is on record here.
    fn lost(&self) -> SubscribeError {
        SubscribeError::SessionEnded(self.0.lock().ended.clone())
    }

    /// Ask for `subscription_id`: its events and its answer.
    fn ask(&self, subscription_id: uuid::Uuid, room: usize) -> Result<Asking, SubscribeError> {
        let mut table = self.0.lock();
        if table.ended.is_some() {
            return Err(SubscribeError::SessionEnded(table.ended.clone()));
        }
        let (events_tx, events) = mpsc::channel(room.max(1));
        let (answered, answer) = oneshot::channel();
        table.asked.insert(subscription_id, Asked { events: events_tx, answered });
        Ok(Asking { events, answer })
    }

    /// `subscription_id` is asked for and active no longer.
    fn forget(&self, subscription_id: uuid::Uuid) {
        let mut table = self.0.lock();
        table.asked.remove(&subscription_id);
        table.active.remove(&subscription_id);
    }

    /// `topics` are `subscription_id`'s no longer; whether it has any left.
    fn forget_topics(&self, subscription_id: uuid::Uuid, topics: &[[u8; 32]]) -> bool {
        let mut table = self.0.lock();
        let Some(active) = table.active.get_mut(&subscription_id) else { return false };
        for topic in topics {
            active.topics.remove(topic);
        }
        let has_topics = !active.topics.is_empty();
        if !has_topics {
            table.active.remove(&subscription_id);
        }
        has_topics
    }

    /// Wait for the peer's answer to an UNSUBSCRIBE of `subscription_id`.
    ///
    /// # Errors
    ///
    /// `SessionEnded` when the session has ended.
    fn ending(&self, subscription_id: uuid::Uuid) -> Result<oneshot::Receiver<()>, SubscribeError> {
        let mut table = self.0.lock();
        if table.ended.is_some() {
            return Err(SubscribeError::SessionEnded(table.ended.clone()));
        }
        let (ended, answer) = oneshot::channel();
        table.ending.insert(subscription_id, ended);
        Ok(answer)
    }
}

/// A subscription asked for: where its events will come, and its answer.
struct Asking {
    events: mpsc::Receiver<Event>,
    answer: oneshot::Receiver<Result<Vec<[u8; 32]>, SubscribeError>>,
}

/// Ask the peer for `topics` under `conditions` and wait up to `within`
/// for its answer.
pub(crate) async fn subscribe(
    subscribed: &Arc<Subscribed>,
    outbound: &OutboundSender,
    room: usize,
    topics: &[Topic],
    conditions: &[u8],
    within: Duration,
) -> Result<Subscription, SubscribeError> {
    if topics.is_empty() {
        return Err(SubscribeError::NoTopic);
    }
    let id = uuid::Uuid::now_v7();
    let request = OutboundFrame::subscribe(id, topics.iter().map(|topic| (topic.hash(), topic.name())), conditions)
        .map_err(SubscribeError::Encode)?;

    let Asking { events, answer } = subscribed.ask(id, room)?;
    // From here the subscription is withdrawn if this is given up on,
    // by its deadline or by its caller.
    let mut withdrawn = Withdrawn { subscribed, outbound, id, armed: true };
    let answered = tokio::time::timeout(within, async {
        outbound.send_when_room(request).await?;
        answer.await.unwrap_or_else(|_| Err(subscribed.lost()))
    })
    .await;
    let topics = match answered {
        Ok(Ok(topics)) => topics,
        Ok(Err(error)) => {
            // Refused, lost, or never sent: the peer holds nothing of it.
            withdrawn.armed = false;
            subscribed.forget(id);
            return Err(error);
        }
        Err(_) => return Err(SubscribeError::Timeout),
    };
    withdrawn.armed = false;
    Ok(Subscription { id, topics, events, subscribed: Arc::clone(subscribed), outbound: outbound.clone(), ended: false })
}

/// A subscription asked for and given up on before the peer answered: it
/// is forgotten here and withdrawn at the peer, which may have registered
/// it.
struct Withdrawn<'client> {
    subscribed: &'client Subscribed,
    outbound: &'client OutboundSender,
    id: uuid::Uuid,
    armed: bool,
}

impl Drop for Withdrawn<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.subscribed.forget(self.id);
            withdraw(self.outbound, self.id);
        }
    }
}

/// Tell the peer `subscription_id` is ended, without waiting for room or
/// for its answer: for an end nobody waits on.
fn withdraw(outbound: &OutboundSender, subscription_id: uuid::Uuid) {
    let sent =
        OutboundFrame::unsubscribe(subscription_id, &[]).map_err(SubscribeError::Encode).and_then(|frame| Ok(outbound.send(frame)?));
    if let Err(error) = sent {
        // The session's end ends it at the peer too; with the session
        // live and its window full, the peer keeps publishing to a
        // subscription nobody holds, which costs it the events' sending.
        tracing::debug!(%subscription_id, %error, "client: UNSUBSCRIBE not queued");
    }
}

/// A subscription the peer has registered: its events, in the order the
/// peer published them. Dropping it unsubscribes.
pub struct Subscription {
    id: uuid::Uuid,
    topics: Vec<[u8; 32]>,
    events: mpsc::Receiver<Event>,
    subscribed: Arc<Subscribed>,
    outbound: OutboundSender,
    /// The peer has been told the subscription is ended.
    ended: bool,
}

impl Subscription {
    /// The subscription's id: the name the two ends know it by.
    #[must_use]
    pub fn id(&self) -> uuid::Uuid {
        self.id
    }

    /// The hashes of the topics the peer registered it on, each once.
    #[must_use]
    pub fn topics(&self) -> &[[u8; 32]] {
        &self.topics
    }

    /// The next event; `None` once the session has ended and every event
    /// the subscription held is taken. Cancel-safe.
    pub async fn recv(&mut self) -> Option<Event> {
        self.events.recv().await
    }

    /// End the subscription's interest in `topics`, waiting up to `within`
    /// for the peer's answer: no event on them follows it. The
    /// subscription ends with its last topic.
    ///
    /// # Errors
    ///
    /// `SessionEnded`, `NotQueued`, or `Timeout` (the peer was told, and
    /// did not answer in time).
    pub async fn leave(&mut self, topics: &[Topic], within: Duration) -> Result<(), SubscribeError> {
        let leaving: Vec<[u8; 32]> = topics.iter().map(|topic| *topic.hash()).filter(|topic| self.topics.contains(topic)).collect();
        if leaving.is_empty() {
            return Ok(());
        }
        // Naming every topic is ending the subscription, which an
        // UNSUBSCRIBE naming none says.
        let all = leaving.len() == self.topics.len();
        self.unsubscribe_from(if all { &[] } else { &leaving }, within).await?;
        self.topics.retain(|topic| !leaving.contains(topic));
        if !self.subscribed.forget_topics(self.id, &leaving) {
            self.ended = true;
        }
        Ok(())
    }

    /// End the subscription, waiting up to `within` for the peer's answer:
    /// no event the peer published is still to come for it.
    ///
    /// # Errors
    ///
    /// As [`Self::leave`]. The subscription is ended here either way.
    pub async fn unsubscribe(mut self, within: Duration) -> Result<(), SubscribeError> {
        self.subscribed.forget(self.id);
        let told = self.unsubscribe_from(&[], within).await;
        // Answered, or the session is gone: nothing is left to tell the
        // peer. Otherwise it may not have been told at all (the deadline
        // can pass while the request waits for room), and the drop tells
        // it again, which is harmless to a peer that already heard.
        self.ended = matches!(told, Ok(()) | Err(SubscribeError::SessionEnded(_)));
        told
    }

    /// Send the UNSUBSCRIBE of `topics` (all, when none is named) and wait
    /// up to `within` for its answer.
    async fn unsubscribe_from(&self, topics: &[[u8; 32]], within: Duration) -> Result<(), SubscribeError> {
        let frame = OutboundFrame::unsubscribe(self.id, topics).map_err(SubscribeError::Encode)?;
        let answer = self.subscribed.ending(self.id)?;
        let answered = tokio::time::timeout(within, async {
            self.outbound.send_when_room(frame).await?;
            answer.await.map_err(|_| self.subscribed.lost())
        })
        .await;
        answered.unwrap_or(Err(SubscribeError::Timeout))
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if !self.ended {
            self.subscribed.forget(self.id);
            withdraw(&self.outbound, self.id);
        }
    }
}

impl std::fmt::Debug for Subscription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subscription").field("id", &self.id).field("topics", &self.topics.len()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOOR: [u8; 32] = [0xD0; 32];
    const WINDOW: [u8; 32] = [0x77; 32];

    /// A subscription registered on `topics` with room for `room` events:
    /// the table, its id, and where its events come.
    fn registered(subscribed: &Subscribed, topics: &[[u8; 32]], room: usize) -> (uuid::Uuid, mpsc::Receiver<Event>) {
        let id = uuid::Uuid::now_v7();
        let Asking { events, mut answer } = subscribed.ask(id, room).expect("the session is live");
        subscribed.registered(id, &mut topics.iter().copied());
        assert_eq!(answer.try_recv().expect("answered").expect("registered"), topics);
        (id, events)
    }

    fn event(payload: &'static [u8]) -> Bytes {
        Bytes::from_static(payload)
    }

    /// The sequence and missed count of each event waiting.
    fn waiting(events: &mut mpsc::Receiver<Event>) -> Vec<(u32, u32)> {
        std::iter::from_fn(|| events.try_recv().ok()).map(|event| (event.sequence, event.missed)).collect()
    }

    #[test]
    fn an_event_reaches_every_subscription_that_has_its_topic_and_no_other() {
        let subscribed = Subscribed::default();
        let (_, mut doors) = registered(&subscribed, &[DOOR], 8);
        let (_, mut both) = registered(&subscribed, &[DOOR, WINDOW], 8);
        let (_, mut windows) = registered(&subscribed, &[WINDOW], 8);

        subscribed.published(&DOOR, 0, &event(b"open"));
        assert_eq!(waiting(&mut doors), [(0, 0)]);
        assert_eq!(waiting(&mut both), [(0, 0)]);
        assert_eq!(waiting(&mut windows), Vec::new());
    }

    #[test]
    fn a_subscriptions_first_event_misses_nothing_whatever_its_sequence() {
        let subscribed = Subscribed::default();
        // The peer has published 40 events on the topic to this session
        // already, for another subscription.
        let (_, mut late) = registered(&subscribed, &[DOOR], 8);
        subscribed.published(&DOOR, 40, &event(b"open"));
        subscribed.published(&DOOR, 41, &event(b"shut"));
        assert_eq!(waiting(&mut late), [(40, 0), (41, 0)]);
    }

    #[test]
    fn events_the_peer_could_not_send_are_counted_by_the_gap_in_their_sequence() {
        let subscribed = Subscribed::default();
        let (_, mut doors) = registered(&subscribed, &[DOOR], 8);
        subscribed.published(&DOOR, 5, &event(b"a"));
        subscribed.published(&DOOR, 9, &event(b"b"));
        subscribed.published(&DOOR, 10, &event(b"c"));
        assert_eq!(waiting(&mut doors), [(5, 0), (9, 3), (10, 0)]);

        // The sequence wraps as the publisher's does.
        subscribed.published(&DOOR, u32::MAX, &event(b"d"));
        let _ = waiting(&mut doors);
        subscribed.published(&DOOR, 1, &event(b"e"));
        assert_eq!(waiting(&mut doors), [(1, 1)], "sequence 0 was missed");
    }

    #[test]
    fn events_a_subscription_has_no_room_for_are_counted_with_the_next_it_takes() {
        let subscribed = Subscribed::default();
        let (_, mut slow) = registered(&subscribed, &[DOOR], 2);
        let (_, mut fast) = registered(&subscribed, &[DOOR], 8);
        for sequence in 0..5 {
            subscribed.published(&DOOR, sequence, &event(b"x"));
        }
        // The slow one kept two and missed three; the other missed none
        // for it.
        assert_eq!(waiting(&mut slow), [(0, 0), (1, 0)]);
        assert_eq!(waiting(&mut fast), [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)]);
        subscribed.published(&DOOR, 5, &event(b"y"));
        assert_eq!(waiting(&mut slow), [(5, 3)]);
    }

    #[test]
    fn a_refusal_and_the_sessions_end_answer_who_asked() {
        let subscribed = Subscribed::default();
        let (refused_id, lost_id) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
        let mut refused = subscribed.ask(refused_id, 4).expect("live");
        let mut lost = subscribed.ask(lost_id, 4).expect("live");
        let (_, mut active) = registered(&subscribed, &[DOOR], 4);
        subscribed.published(&DOOR, 0, &event(b"held"));

        subscribed.refused(refused_id, FailureCode::SubscriptionQuotaExhausted);
        assert!(matches!(
            refused.answer.try_recv(),
            Ok(Err(SubscribeError::Refused(FailureCode::SubscriptionQuotaExhausted)))
        ));

        subscribed.session_ended(&SessionOutcome::RotationTimeout);
        assert!(matches!(lost.answer.try_recv(), Ok(Err(SubscribeError::SessionEnded(Some(SessionOutcome::RotationTimeout))))));
        // What an active subscription held is still its to take; then it ends.
        assert_eq!(waiting(&mut active), [(0, 0)]);
        assert!(matches!(active.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)));
        // Asked after the end: told the same, with how it ended.
        assert!(matches!(
            subscribed.ask(uuid::Uuid::now_v7(), 4),
            Err(SubscribeError::SessionEnded(Some(SessionOutcome::RotationTimeout)))
        ));
    }

    #[test]
    fn a_topic_left_is_delivered_no_longer_and_the_subscription_ends_with_its_last() {
        let subscribed = Subscribed::default();
        let (id, mut events) = registered(&subscribed, &[DOOR, WINDOW], 8);
        assert!(subscribed.forget_topics(id, &[DOOR]), "it has a topic left");
        subscribed.published(&DOOR, 0, &event(b"open"));
        subscribed.published(&WINDOW, 0, &event(b"open"));
        assert_eq!(waiting(&mut events).len(), 1, "the window's event only");
        assert!(!subscribed.forget_topics(id, &[WINDOW]), "ended with its last topic");
        assert!(matches!(events.try_recv(), Err(mpsc::error::TryRecvError::Disconnected)));
    }
}
