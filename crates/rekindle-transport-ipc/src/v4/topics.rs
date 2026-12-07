//! Publishing events on topics.
//!
//! A topic is named by its hash. A subscriber asks a publisher for topics
//! (CHANNEL_SUBSCRIBE), the publisher keeps that interest per session
//! (`handlers::channel::subscribe::PeerInterest`), and an event published
//! on a topic is sent to the sessions whose peer asked for it, and to no
//! other: a session with no interest costs a lookup.
//!
//! Publishing never waits. An event for a subscriber whose session has no
//! room for it (the subscriber is not reading) is not queued, and still
//! takes its sequence on the topic for that subscriber: the next event
//! that does reach it carries a sequence that says how many it missed. A
//! subscriber that falls behind therefore loses events, is told exactly
//! how many, and keeps its session and everything else it carries; no
//! other subscriber, and no publisher, is held back by it.
//!
//! A subscription's conditions (`conditions`) are evaluated here, where
//! the event is published: an event they refuse is neither sealed nor
//! sent, and takes no sequence.

use std::collections::HashMap;
use std::sync::Arc;

use crate::v4::conditions::evaluator::{evaluate, EvalContext};
use crate::v4::handlers::channel::subscribe::PeerInterest;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::outbound::{OutboundFrame, OutboundSender, SendFrameError};

/// The most conditions of one subscription evaluated for an event.
const MAX_CONDITIONS: usize = 16;

/// A topic: a name, and the hash a session carries it as (BLAKE3 of the
/// name's bytes). Two ends that name a topic alike mean the same topic.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Topic {
    hash: [u8; 32],
    name: Box<str>,
}

impl Topic {
    /// The topic `name`.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self { hash: *blake3::hash(name.as_bytes()).as_bytes(), name: name.into() }
    }

    #[must_use]
    pub fn hash(&self) -> &[u8; 32] {
        &self.hash
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// What became of an event published to one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Published {
    /// Queued for the subscriber, in order with everything else the
    /// session sends.
    Sent,
    /// The session's peer has no subscription that wants the event:
    /// nothing was sent, and nothing counted.
    NoInterest,
    /// The peer wants the event and its session has no room for it: not
    /// sent. The topic's sequence for that subscriber moved on, so it
    /// learns of the miss from the next event that reaches it.
    Missed,
    /// The event is published at a clearance above the one the session
    /// agreed: it is not this peer's to have, whatever it subscribed to.
    /// Nothing was sent, and nothing counted.
    Withheld,
}

/// Why an event was not published.
#[derive(Debug)]
pub enum PublishError {
    /// The event is larger than the lane that carries it takes.
    TooLarge(SendFrameError),
    /// The session has ended.
    Closed,
}

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(error) => write!(f, "event not sent: {error}"),
            Self::Closed => f.write_str("the session has ended"),
        }
    }
}

impl std::error::Error for PublishError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::TooLarge(error) => Some(error),
            Self::Closed => None,
        }
    }
}

/// Publishes this end's events to one session's peer.
#[derive(Clone)]
pub struct Publisher {
    interest: PeerInterest,
    outbound: OutboundSender,
    /// The clearance the session agreed: the highest an event sent on it
    /// may be published at.
    clearance: Clearance,
    /// This end's peer id: the sender a subscription's conditions are
    /// evaluated against.
    local_peer_id: [u8; 32],
}

impl Publisher {
    /// A publisher to the peer whose subscriptions `interest` holds,
    /// sending on `outbound`.
    #[must_use]
    pub fn new(interest: PeerInterest, outbound: OutboundSender, clearance: Clearance, local_peer_id: [u8; 32]) -> Self {
        Self { interest, outbound, clearance, local_peer_id }
    }

    /// Publish `payload` on `topic`, at the clearance `level`, to the
    /// session's peer: if the session agreed at least that clearance and
    /// a subscription of the peer's wants the event. Never waits.
    ///
    /// The level is the event's, stated by whoever publishes it, and the
    /// event carries it. A session is sent nothing above the clearance it
    /// agreed, which is the lower of what its two ends were admitted at:
    /// subscribing to a topic does not entitle a peer to what is
    /// published on it above its clearance.
    ///
    /// # Errors
    ///
    /// [`PublishError`]. An event that cannot be sent for its size has
    /// taken its sequence all the same: the subscriber counts it missed.
    pub fn publish(&self, topic: &Topic, level: Clearance, payload: &[u8]) -> Result<Published, PublishError> {
        const NANOS_A_SECOND: u64 = 1_000_000_000;
        const SECONDS_A_DAY: u64 = 86_400;

        // Before the topic's sequence is looked at: an event withheld
        // takes none, and its subscriber learns nothing of it.
        if level > self.clearance {
            return Ok(Published::Withheld);
        }
        let published_at = crate::v4::clock::wall_now().as_nanos();
        let context = EvalContext {
            sender_peer_id: &self.local_peer_id,
            sender_clearance: level,
            frame_body_len: u32::try_from(payload.len()).unwrap_or(u32::MAX),
            topic_hash: Some(topic.hash()),
            transfer_id: None,
            chunk_index: None,
            wall_clock_secs_since_midnight: u32::try_from(published_at / NANOS_A_SECOND % SECONDS_A_DAY)
                .expect("fewer seconds than a day has fit a u32"),
            event_priority: None,
        };
        // Conditions that do not evaluate admit nothing.
        let wanted = self
            .interest
            .registry()
            .publication(topic.hash(), |conditions| evaluate(conditions, &context, MAX_CONDITIONS).unwrap_or(false));
        let Some(event_seq) = wanted else {
            return Ok(Published::NoInterest);
        };

        let event = OutboundFrame::publish(*topic.hash(), event_seq, published_at, level, payload);
        // From the send window alone (`OutboundSender::offer`): an event
        // takes none of what the lanes' own answers are sent from.
        match self.outbound.offer(event) {
            Ok(()) => Ok(Published::Sent),
            Err(SendFrameError::Full) => Ok(Published::Missed),
            Err(error @ SendFrameError::TooLarge { .. }) => Err(PublishError::TooLarge(error)),
            Err(SendFrameError::Closed) => Err(PublishError::Closed),
        }
    }
}

/// What became of an event published to every session of a server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Fanout {
    /// Sessions the event was queued for.
    pub sent: usize,
    /// Sessions whose peer wants the event and had no room for it.
    pub missed: usize,
}

/// A server's live sessions, for publishing an event to every one whose
/// peer subscribed to its topic. A session is among them from the moment
/// its lanes run until it ends.
#[derive(Clone, Default)]
pub struct Topics(Arc<parking_lot::Mutex<HashMap<u64, Publisher>>>);

impl Topics {
    /// Publish `payload` on `topic`, at the clearance `level`, to every
    /// live session that agreed at least that clearance and whose peer has
    /// a subscription that wants it ([`Publisher::publish`]). Never waits;
    /// a session that ends meanwhile is passed over.
    ///
    /// # Errors
    ///
    /// `TooLarge` for an event no session can carry: nothing more is sent
    /// of it.
    pub fn publish(&self, topic: &Topic, level: Clearance, payload: &[u8]) -> Result<Fanout, PublishError> {
        self.to_every_session_but(None, topic, level, payload)
    }

    /// Publish to every other session an event the peer of the session
    /// `from` published to this end (`FrameRouter::on_publish`, whose
    /// `ConnectionInfo::conn_id` it is), at the level it was published at:
    /// what a server that carries its peers' events to one another does
    /// with each. The session it came from is not sent its own event back.
    ///
    /// # Errors
    ///
    /// As [`Self::publish`].
    pub fn relay(&self, from: u64, topic: &Topic, level: Clearance, payload: &[u8]) -> Result<Fanout, PublishError> {
        self.to_every_session_but(Some(from), topic, level, payload)
    }

    fn to_every_session_but(&self, origin: Option<u64>, topic: &Topic, level: Clearance, payload: &[u8]) -> Result<Fanout, PublishError> {
        // The sessions as they are now, taken with the lock let go before
        // anything is sent.
        let sessions: Vec<Publisher> =
            self.0.lock().iter().filter(|(conn_id, _)| Some(**conn_id) != origin).map(|(_, session)| session.clone()).collect();
        let mut fanout = Fanout::default();
        for session in &sessions {
            match session.publish(topic, level, payload) {
                Ok(Published::Sent) => fanout.sent += 1,
                Ok(Published::Missed) => fanout.missed += 1,
                Ok(Published::NoInterest | Published::Withheld) | Err(PublishError::Closed) => {}
                Err(error @ PublishError::TooLarge(_)) => return Err(error),
            }
        }
        Ok(fanout)
    }

    /// The session `conn_id` is live, published to through `publisher`,
    /// until what is returned is dropped.
    #[must_use]
    pub(crate) fn live(&self, conn_id: u64, publisher: Publisher) -> LiveSession {
        self.0.lock().insert(conn_id, publisher);
        LiveSession { topics: self.clone(), conn_id }
    }
}

/// One session among a server's [`Topics`], until dropped.
pub(crate) struct LiveSession {
    topics: Topics,
    conn_id: u64,
}

impl Drop for LiveSession {
    fn drop(&mut self) {
        self.topics.0.lock().remove(&self.conn_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCAL: [u8; 32] = [0x11; 32];

    /// A session to publish to: its publisher, its peer's interest, the
    /// connection's end of its outbound queue, and its sender.
    struct Session {
        publisher: Publisher,
        interest: PeerInterest,
        queued: crate::v4::wire::outbound::OutboundReceiver,
        outbound: OutboundSender,
    }

    fn session() -> Session {
        let interest = PeerInterest::new(8);
        // The least window a session has, and no reserve.
        let (outbound, queued) = OutboundSender::queue(0, 0);
        let publisher = Publisher::new(interest.clone(), outbound.clone(), Clearance::Internal, LOCAL);
        Session { publisher, interest, queued, outbound }
    }

    /// The topic and sequence of the next event queued; taking it is its
    /// being written.
    fn next_event(queued: &mut crate::v4::wire::outbound::OutboundReceiver) -> Option<([u8; 32], u32)> {
        use crate::v4::codec::datagram::publish as codec;
        use crate::v4::wire::frame_kind::DatagramKind;

        let frame = queued.queued()?.frame;
        let OutboundFrame::Datagram { kind: DatagramKind::Publish, payload } = &frame else {
            panic!("a PUBLISH, not {frame:?}");
        };
        let event = codec::decode(payload).expect("a PUBLISH decodes");
        Some((event.topic_hash, event.event_seq))
    }

    #[test]
    fn a_topic_is_its_names_hash() {
        let topic = Topic::named("sensors/door");
        assert_eq!((topic.name(), topic.hash()), ("sensors/door", blake3::hash(b"sensors/door").as_bytes()));
        assert_eq!(topic, Topic::named("sensors/door"));
        assert_ne!(topic.hash(), Topic::named("sensors/window").hash());
    }

    #[test]
    fn an_event_is_sent_only_where_the_peer_subscribed_and_numbered_per_topic() {
        let Session { publisher, interest, mut queued, .. } = session();
        let (door, window) = (Topic::named("door"), Topic::named("window"));

        assert_eq!(publisher.publish(&door, Clearance::Internal,b"open").unwrap(), Published::NoInterest);
        assert!(next_event(&mut queued).is_none(), "nothing is sent to a peer that asked for nothing");

        interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);
        assert_eq!(publisher.publish(&door, Clearance::Internal,b"open").unwrap(), Published::Sent);
        assert_eq!(publisher.publish(&window, Clearance::Internal,b"open").unwrap(), Published::NoInterest);
        assert_eq!(publisher.publish(&door, Clearance::Internal,b"shut").unwrap(), Published::Sent);
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 0)));
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 1)));
        assert!(next_event(&mut queued).is_none());
    }

    #[test]
    fn an_event_with_no_room_is_missed_and_the_next_says_so_by_its_sequence() {
        use crate::v4::wire::lane::Lane;

        let Session { publisher, interest, mut queued, outbound } = session();
        let door = Topic::named("door");
        interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);

        assert_eq!(publisher.publish(&door, Clearance::Internal,b"first").unwrap(), Published::Sent);
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 0)));
        // The session's whole send window is taken by what it has yet to
        // write: its peer is not reading.
        let unwritten = outbound.try_reserve(Lane::Data).expect("the window is empty");
        assert_eq!(publisher.publish(&door, Clearance::Internal,b"second").unwrap(), Published::Missed);
        assert_eq!(publisher.publish(&door, Clearance::Internal,b"third").unwrap(), Published::Missed);
        assert!(next_event(&mut queued).is_none(), "a missed event is not queued");
        // The peer reads: the window has room again.
        drop(unwritten);
        assert_eq!(publisher.publish(&door, Clearance::Internal,b"fourth").unwrap(), Published::Sent);
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 3)), "two sequences skipped: two events missed");
    }

    /// Subscribing does not entitle: a session is sent nothing published
    /// above the clearance it agreed, and is not told there was anything.
    #[test]
    fn an_event_above_the_sessions_clearance_is_withheld_and_takes_no_sequence() {
        let Session { publisher, interest, mut queued, .. } = session();
        let door = Topic::named("door");
        interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);

        assert_eq!(publisher.publish(&door, Clearance::Secret, b"sealed").unwrap(), Published::Withheld);
        assert!(next_event(&mut queued).is_none(), "nothing is sent");
        // At the session's own clearance, and below it, the event is sent,
        // and its sequence shows nothing was missed before it.
        assert_eq!(publisher.publish(&door, Clearance::Internal, b"open").unwrap(), Published::Sent);
        assert_eq!(publisher.publish(&door, Clearance::Public, b"shut").unwrap(), Published::Sent);
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 0)));
        assert_eq!(next_event(&mut queued), Some((*door.hash(), 1)));
    }

    /// An event carries the level it was published at, which is what its
    /// receiver holds it to.
    #[test]
    fn an_event_states_the_level_it_was_published_at() {
        use crate::v4::codec::datagram::publish as codec;

        let Session { publisher, interest, mut queued, .. } = session();
        let door = Topic::named("door");
        interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);
        publisher.publish(&door, Clearance::Public, b"open").unwrap();
        let frame = queued.queued().expect("queued").frame;
        let OutboundFrame::Datagram { payload, .. } = &frame else { panic!("a PUBLISH, not {frame:?}") };
        assert_eq!(codec::decode(payload).expect("a PUBLISH decodes").sender_clearance, Clearance::Public);
    }

    #[test]
    fn an_event_relayed_goes_to_every_session_that_asked_but_the_one_it_came_from() {
        let topics = Topics::default();
        let door = Topic::named("door");
        let (mut origin, mut other) = (session(), session());
        origin.interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);
        other.interest.registry().register(uuid::Uuid::from_u128(2), [*door.hash()].into_iter(), &[]);
        let _origin = topics.live(1, origin.publisher.clone());
        let _other = topics.live(2, other.publisher.clone());

        assert_eq!(topics.relay(1, &door, Clearance::Internal, b"open").unwrap(), Fanout { sent: 1, missed: 0 });
        assert!(next_event(&mut origin.queued).is_none(), "its own event is not sent back to it");
        assert!(next_event(&mut other.queued).is_some());
    }

    #[test]
    fn a_server_publishes_to_every_live_session_that_asked() {
        let topics = Topics::default();
        let door = Topic::named("door");
        let (mut first, mut second, mut third) = (session(), session(), session());
        first.interest.registry().register(uuid::Uuid::from_u128(1), [*door.hash()].into_iter(), &[]);
        third.interest.registry().register(uuid::Uuid::from_u128(3), [*door.hash()].into_iter(), &[]);
        let _first = topics.live(1, first.publisher.clone());
        let _second = topics.live(2, second.publisher.clone());
        let third_live = topics.live(3, third.publisher.clone());

        assert_eq!(topics.publish(&door, Clearance::Internal,b"open").unwrap(), Fanout { sent: 2, missed: 0 });
        assert!(next_event(&mut first.queued).is_some() && next_event(&mut third.queued).is_some());
        assert!(next_event(&mut second.queued).is_none(), "the session that asked for nothing is sent nothing");

        // A session that has ended is published to no longer.
        drop(third_live);
        assert_eq!(topics.publish(&door, Clearance::Internal,b"shut").unwrap(), Fanout { sent: 1, missed: 0 });
        assert!(next_event(&mut third.queued).is_none());
    }
}
