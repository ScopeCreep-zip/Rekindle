//! CHANNEL_SUBSCRIBE and its answers, and the record of what the peer has
//! subscribed to.
//!
//! A subscription runs one way: the subscriber sends SUBSCRIBE, the
//! publisher registers it and answers. What is registered here is
//! therefore the **peer's** interest in this end's events
//! ([`PeerInterest`]): the Control lane registers it, and whoever
//! publishes to the peer reads it (`topics::Publisher`). What this end has
//! subscribed to at the peer is the subscriber's own to keep; the peer's
//! answers to it reach the application through the router
//! ([`acknowledged`], [`refused`]).
//!
//! Every SUBSCRIBE that decodes is answered naming its subscription:
//! SUBSCRIBE_ACK with the topics it now has, or SUBSCRIBE_DENY with why it
//! has none.

use std::collections::HashMap;
use std::sync::Arc;

use crate::v4::codec::channel::subscribe as codec;
use crate::v4::codec::HashList;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

// ── Handlers ────────────────────────────────────────────────────

/// Register the peer's subscription and answer SUBSCRIBE_ACK with the
/// topics it now has, or SUBSCRIBE_DENY when the session holds as many
/// subscriptions as it may. A SUBSCRIBE under an id already registered
/// replaces that subscription.
///
/// # Errors
///
/// `Codec` for a payload that is no SUBSCRIBE.
pub fn handle(
    subscriptions: &mut SubscriptionRegistry,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let sub = codec::decode(payload)?;
    let topics = sub.topics.iter().map(|topic| topic.topic_hash);
    let answer = if let Some(accepted) = subscriptions.register(sub.subscription_id, topics, sub.conditions) {
        let ack = codec::SubscribeAckPayload { subscription_id: sub.subscription_id, accepted_hashes: HashList::of(accepted) };
        OutboundFrame::Channel { kind: ChannelKind::SubscribeAck, payload: Payload::try_write(|buf| codec::encode_ack(&ack, buf))? }
    } else {
        let deny = codec::SubscribeDenyPayload {
            subscription_id: sub.subscription_id,
            reason: FailureCode::SubscriptionQuotaExhausted,
        };
        OutboundFrame::Channel { kind: ChannelKind::SubscribeDeny, payload: Payload::write(|buf| codec::encode_deny(&deny, buf)) }
    };
    outbound.push(answer);
    Ok(())
}

/// The peer registered a subscription of ours (SUBSCRIBE_ACK): the
/// application is told the topics it has.
///
/// # Errors
///
/// `Codec` for a payload that is no SUBSCRIBE_ACK.
pub fn acknowledged(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let ack = codec::decode_ack(payload)?;
    router.on_subscribed(info, ack.subscription_id, &mut ack.accepted_hashes.iter());
    Ok(())
}

/// The peer refused a subscription of ours (SUBSCRIBE_DENY): the
/// application is told why.
///
/// # Errors
///
/// `Codec` for a payload that is no SUBSCRIBE_DENY.
pub fn refused(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let deny = codec::decode_deny(payload)?;
    router.on_subscription_refused(info, deny.subscription_id, deny.reason);
    Ok(())
}

// ── The peer's interest ─────────────────────────────────────────

/// What the peer has subscribed to of this end's events, shared by the
/// Control lane, which registers it, and whoever publishes to the peer,
/// which reads it. The lock is held for a lookup or a registration, never
/// across a send.
#[derive(Clone)]
pub struct PeerInterest(Arc<parking_lot::Mutex<SubscriptionRegistry>>);

impl PeerInterest {
    /// No subscription, and room for `max_subscriptions`.
    #[must_use]
    pub fn new(max_subscriptions: usize) -> Self {
        Self(Arc::new(parking_lot::Mutex::new(SubscriptionRegistry::new(max_subscriptions))))
    }

    /// The peer's subscriptions, held for one step.
    pub fn registry(&self) -> parking_lot::MutexGuard<'_, SubscriptionRegistry> {
        self.0.lock()
    }
}

/// A subscription: the topics it is interested in, each once, and its
/// conditions.
struct Subscription {
    topics: Vec<[u8; 32]>,
    conditions: Vec<u8>,
}

/// The subscriptions interested in one topic, and the events published on
/// it to their subscriber.
#[derive(Default)]
struct Interested {
    subscriptions: Vec<uuid::Uuid>,
    /// The sequence the next event on the topic takes. Every event
    /// published while the topic has interest takes one, sent or not: a
    /// subscriber reads what it missed off the gap.
    published: u32,
}

/// One session's subscriptions, with an index from each topic to the
/// subscriptions interested in it.
///
/// The index holds exactly what the subscriptions state: a topic is in it
/// while some subscription names it, and names a subscription once.
pub struct SubscriptionRegistry {
    subscriptions: HashMap<uuid::Uuid, Subscription>,
    topic_index: HashMap<[u8; 32], Interested>,
    max_subscriptions: usize,
}

impl SubscriptionRegistry {
    #[must_use]
    pub fn new(max_subscriptions: usize) -> Self {
        Self { subscriptions: HashMap::new(), topic_index: HashMap::new(), max_subscriptions }
    }

    /// Register `sub_id` on `topics` under `conditions`, in place of what
    /// it was registered on before, if anything; the topics it now has,
    /// each once, in the order first named. `None`, and nothing changed,
    /// for a new subscription when the registry holds as many as it may.
    pub fn register(
        &mut self,
        sub_id: uuid::Uuid,
        topics: impl Iterator<Item = [u8; 32]>,
        conditions: &[u8],
    ) -> Option<&[[u8; 32]]> {
        if !self.subscriptions.contains_key(&sub_id) && self.subscriptions.len() >= self.max_subscriptions {
            return None;
        }
        self.remove(&sub_id);
        let mut named = Vec::with_capacity(topics.size_hint().0);
        for topic in topics {
            let interested = self.topic_index.entry(topic).or_default();
            // A topic named twice is one interest.
            if !interested.subscriptions.contains(&sub_id) {
                interested.subscriptions.push(sub_id);
                named.push(topic);
            }
        }
        let registered = self.subscriptions.entry(sub_id).or_insert(Subscription { topics: named, conditions: conditions.to_vec() });
        Some(&registered.topics)
    }

    /// End the subscription `sub_id`; whether it was registered.
    pub fn remove(&mut self, sub_id: &uuid::Uuid) -> bool {
        let Some(sub) = self.subscriptions.remove(sub_id) else { return false };
        for topic in &sub.topics {
            self.unindex(topic, sub_id);
        }
        true
    }

    /// End `sub_id`'s interest in each of `topics`; the subscription ends
    /// with its last topic.
    pub fn remove_topics(&mut self, sub_id: &uuid::Uuid, topics: impl Iterator<Item = [u8; 32]>) {
        let Some(sub) = self.subscriptions.get_mut(sub_id) else { return };
        let mut ended = Vec::new();
        for topic in topics {
            if let Some(position) = sub.topics.iter().position(|named| *named == topic) {
                sub.topics.swap_remove(position);
                ended.push(topic);
            }
        }
        if sub.topics.is_empty() {
            self.subscriptions.remove(sub_id);
        }
        for topic in &ended {
            self.unindex(topic, sub_id);
        }
    }

    /// Take `sub_id` out of `topic`'s entry of the index, and the entry
    /// with its last subscription.
    fn unindex(&mut self, topic: &[u8; 32], sub_id: &uuid::Uuid) {
        if let Some(interested) = self.topic_index.get_mut(topic) {
            interested.subscriptions.retain(|id| id != sub_id);
            if interested.subscriptions.is_empty() {
                self.topic_index.remove(topic);
            }
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.subscriptions.len()
    }

    /// The subscriptions interested in `topic`, in the order they
    /// registered it.
    #[must_use]
    pub fn subscriptions_for_topic(&self, topic: &[u8; 32]) -> &[uuid::Uuid] {
        self.topic_index.get(topic).map(|interested| interested.subscriptions.as_slice()).unwrap_or_default()
    }

    #[must_use]
    pub fn conditions(&self, sub_id: &uuid::Uuid) -> Option<&[u8]> {
        self.subscriptions.get(sub_id).map(|s| s.conditions.as_slice())
    }

    /// An event is published on `topic`: the sequence it takes for this
    /// subscriber, when a subscription interested in the topic wants it
    /// (it has no conditions, or `passes` them). `None`, and no sequence
    /// taken, when none does: the event is not for this subscriber.
    pub fn publication(&mut self, topic: &[u8; 32], mut passes: impl FnMut(&[u8]) -> bool) -> Option<u32> {
        let Self { subscriptions, topic_index, .. } = self;
        let interested = topic_index.get_mut(topic)?;
        let wanted = interested
            .subscriptions
            .iter()
            .filter_map(|id| subscriptions.get(id))
            .any(|subscription| subscription.conditions.is_empty() || passes(&subscription.conditions));
        if !wanted {
            return None;
        }
        let sequence = interested.published;
        interested.published = sequence.wrapping_add(1);
        Some(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;

    const A: [u8; 32] = [0xA; 32];
    const B: [u8; 32] = [0xB; 32];
    const C: [u8; 32] = [0xC; 32];

    fn id(n: u128) -> uuid::Uuid {
        uuid::Uuid::from_u128(n)
    }

    #[test]
    fn a_subscription_registered_again_replaces_what_it_was_on() {
        let mut registry = SubscriptionRegistry::new(4);
        assert_eq!(registry.register(id(1), [A, B].into_iter(), b"old"), Some(&[A, B][..]));
        assert_eq!(registry.register(id(1), [B, C].into_iter(), b"new"), Some(&[B, C][..]));
        assert_eq!(registry.count(), 1);
        // Nothing of the first registration is left in the index.
        assert_eq!(registry.subscriptions_for_topic(&A), [] as [uuid::Uuid; 0]);
        assert_eq!(registry.subscriptions_for_topic(&B), [id(1)]);
        assert_eq!(registry.subscriptions_for_topic(&C), [id(1)]);
        assert_eq!(registry.conditions(&id(1)), Some(&b"new"[..]));
    }

    #[test]
    fn a_topic_named_twice_is_one_interest() {
        let mut registry = SubscriptionRegistry::new(4);
        assert_eq!(registry.register(id(1), [A, A, B, A].into_iter(), &[]), Some(&[A, B][..]));
        assert_eq!(registry.subscriptions_for_topic(&A), [id(1)]);
    }

    #[test]
    fn the_quota_refuses_a_new_subscription_and_not_one_registered_again() {
        let mut registry = SubscriptionRegistry::new(1);
        assert!(registry.register(id(1), [A].into_iter(), &[]).is_some());
        assert_eq!(registry.register(id(2), [A].into_iter(), &[]), None);
        assert_eq!(registry.subscriptions_for_topic(&A), [id(1)], "a refused subscription changed nothing");
        assert!(registry.register(id(1), [B].into_iter(), &[]).is_some());
        assert!(registry.remove(&id(1)));
        assert!(registry.register(id(2), [A].into_iter(), &[]).is_some());
    }

    #[test]
    fn interest_ends_by_topic_and_the_subscription_with_its_last() {
        let mut registry = SubscriptionRegistry::new(4);
        registry.register(id(1), [A, B].into_iter(), &[]);
        registry.register(id(2), [A].into_iter(), &[]);
        registry.remove_topics(&id(1), [A, C].into_iter());
        assert_eq!(registry.subscriptions_for_topic(&A), [id(2)]);
        assert_eq!((registry.subscriptions_for_topic(&B), registry.count()), (&[id(1)][..], 2));
        registry.remove_topics(&id(1), [B].into_iter());
        assert_eq!(registry.count(), 1);
        assert_eq!(registry.subscriptions_for_topic(&B), [] as [uuid::Uuid; 0]);
        assert!(!registry.remove(&id(1)), "ended with its last topic");
    }

    #[test]
    fn an_event_takes_a_sequence_only_where_a_subscription_wants_it() {
        let mut registry = SubscriptionRegistry::new(4);
        assert_eq!(registry.publication(&A, |_| true), None, "no interest: not for this subscriber");

        registry.register(id(1), [A].into_iter(), b"only-some");
        assert_eq!(registry.publication(&A, |_| false), None, "its conditions refuse the event: no sequence is taken");
        assert_eq!(registry.publication(&A, |conditions| conditions == b"only-some"), Some(0));
        assert_eq!(registry.publication(&A, |_| true), Some(1));
        assert_eq!(registry.publication(&B, |_| true), None, "another topic");

        // A second subscription without conditions wants every event; the
        // topic's sequence is one, whichever subscription wants it.
        registry.register(id(2), [A].into_iter(), &[]);
        assert_eq!(registry.publication(&A, |_| false), Some(2));

        // Interest ended and begun again starts the topic anew.
        registry.remove(&id(1));
        registry.remove(&id(2));
        registry.register(id(3), [A].into_iter(), &[]);
        assert_eq!(registry.publication(&A, |_| true), Some(0));
    }

    fn subscribe(sub_id: uuid::Uuid, topics: &[[u8; 32]]) -> Vec<u8> {
        let subscribe = codec::SubscribePayload {
            subscription_id: sub_id,
            topics: topics.iter().map(|topic| codec::TopicEntry { topic_hash: *topic, topic_string: b"t" }).collect(),
            conditions: &[],
        };
        let mut payload = Vec::new();
        codec::encode(&subscribe, &mut payload).unwrap();
        payload
    }

    #[test]
    fn a_subscribe_is_answered_with_the_topics_it_has() {
        let mut registry = SubscriptionRegistry::new(4);
        let mut outbound = Vec::new();
        handle(&mut registry, &mut outbound, &subscribe(id(7), &[A, A, B])).unwrap();
        let [OutboundFrame::Channel { kind: ChannelKind::SubscribeAck, payload: ack }] = &outbound[..] else {
            panic!("one SUBSCRIBE_ACK, not {outbound:?}");
        };
        let ack = codec::decode_ack(ack).unwrap();
        assert_eq!((ack.subscription_id, ack.accepted_hashes.iter().collect::<Vec<_>>()), (id(7), vec![A, B]));
    }

    #[test]
    fn a_subscribe_beyond_the_quota_is_denied_by_name_and_the_session_goes_on() {
        let mut registry = SubscriptionRegistry::new(1);
        let mut outbound = Vec::new();
        handle(&mut registry, &mut outbound, &subscribe(id(1), &[A])).unwrap();
        handle(&mut registry, &mut outbound, &subscribe(id(2), &[B])).expect("a refusal is an answer, not an error");
        let [_, OutboundFrame::Channel { kind: ChannelKind::SubscribeDeny, payload: deny }] = &outbound[..] else {
            panic!("an ACK then a DENY, not {outbound:?}");
        };
        assert_eq!(
            codec::decode_deny(deny),
            Ok(codec::SubscribeDenyPayload { subscription_id: id(2), reason: FailureCode::SubscriptionQuotaExhausted })
        );
        assert_eq!(registry.subscriptions_for_topic(&B), [] as [uuid::Uuid; 0]);
    }

    #[test]
    fn the_peers_answers_reach_the_application() {
        let router = MockRouter::new();
        let info = make_test_connection_info();

        let accepted = [A, B];
        let ack = codec::SubscribeAckPayload { subscription_id: id(4), accepted_hashes: HashList::of(&accepted) };
        let mut payload = Vec::new();
        codec::encode_ack(&ack, &mut payload).unwrap();
        acknowledged(&*router, &info, &payload).unwrap();
        assert_eq!(*router.subscribed.lock(), [(id(4), vec![A, B])]);

        let deny = codec::SubscribeDenyPayload { subscription_id: id(5), reason: FailureCode::SubscriptionQuotaExhausted };
        let mut payload = Vec::new();
        codec::encode_deny(&deny, &mut payload);
        refused(&*router, &info, &payload).unwrap();
        assert_eq!(*router.subscriptions_refused.lock(), [(id(5), FailureCode::SubscriptionQuotaExhausted)]);
    }
}
