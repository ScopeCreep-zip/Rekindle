//! Deliveries: the datagrams a receiver answers for (REQUEST, NOTIFY,
//! PUBLISH), and how each is named in the answer.
//!
//! A delivery is named by its number: its place among the deliveries its
//! sender has sent on the session, counted from one. The number is never
//! on the wire with the delivery. The session's stream is reliable and
//! ordered, so the sender counts as it sends and the receiver as it
//! receives, and the two counts agree.
//!
//! The receiver answers every delivery once:
//!
//! - taken by its application: acknowledged. CHANNEL_ACK states a number
//!   and acknowledges every delivery through it that was not refused, so
//!   one acknowledgement answers however many were taken since the last
//!   ([`Received`]);
//! - not taken: refused, by a CHANNEL_NACK naming its number and carrying
//!   why.
//!
//! A refusal is sent when it is decided, an acknowledgement when the
//! receiver has nothing more to read or owes enough of them. The refusal
//! of a delivery therefore reaches the sender before any acknowledgement
//! through a later one, and the sender has already settled it: an
//! acknowledgement never has to stop short of a refused delivery.
//!
//! The sender keeps the message id of each delivery not yet answered, in
//! the order sent ([`Unacknowledged`]), and tells its application which
//! messages an answer settles.
//!
//! A request is a delivery that asks: taken, it is owed one more answer,
//! the application's (DATAGRAM_REPLY, DATAGRAM_REJECT), which names the
//! request by the same number. The sender keeps the message id of each
//! request it sent until that answer, in the same record, so an answer to
//! a request never sent is known as one by the same comparison an
//! acknowledgement is held to. The numbers rise and are never chosen, so
//! "never sent" is one comparison with the last, and needs no record of
//! what was sent and given up.

use std::collections::{BTreeMap, VecDeque};
use std::num::NonZeroU64;

use crate::v4::wire::frame_kind::{DatagramKind, FrameType};
use crate::v4::wire::outbound::OutboundFrame;

/// Whether a frame of type `frame` is a delivery.
#[must_use]
pub fn is_delivery(frame: FrameType) -> bool {
    matches!(frame, FrameType::Datagram(DatagramKind::Request | DatagramKind::Notify | DatagramKind::Publish))
}

/// What its sender records of a delivery as it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    /// The message id its application knows it by. A delivery that does
    /// not decode as its kind is recorded under the nil id: its receiver
    /// refuses it.
    pub message_id: uuid::Uuid,
    /// Whether it is a request: owed its taker's answer.
    pub asks: bool,
}

/// What the sender records of `frame` when it is a delivery; `None` when
/// it is not.
#[must_use]
pub fn sent(frame: &OutboundFrame) -> Option<Sent> {
    use crate::v4::codec::datagram::{notify, publish, request};
    let OutboundFrame::Datagram { kind, payload } = frame else { return None };
    let (message_id, asks) = match kind {
        DatagramKind::Request => (request::decode(payload).map(|request| request.message_id), true),
        DatagramKind::Notify => (notify::decode(payload).map(|told| told.message_id), false),
        DatagramKind::Publish => (publish::decode(payload).map(|event| event.message_id), false),
        DatagramKind::Reply | DatagramKind::Reject => return None,
    };
    Some(Sent { message_id: message_id.unwrap_or_else(|_| uuid::Uuid::nil()), asks })
}

/// An answer names a delivery its sender has not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NeverSent {
    pub number: u64,
    /// The last delivery sent.
    pub last: u64,
}

/// A sender's deliveries not yet answered, in the order sent.
///
/// The record is the sender's window: with [`Self::is_full`] the sender
/// sends no further frame of its application's until an answer makes
/// room, so an answer is also what lets the next delivery go. Answers
/// arrive in the order of the deliveries they answer (the receiver gives
/// each its answer as it handles it), so what the record holds is the
/// deliveries in flight and never the distance to an old one left
/// unanswered.
#[derive(Debug)]
pub struct Unacknowledged {
    /// The number of the oldest delivery in `awaited`: one more than the
    /// last when none is.
    first: u64,
    /// The message id of each delivery from `first`; `None` for one
    /// already refused.
    awaited: VecDeque<Option<uuid::Uuid>>,
    most: usize,
    /// The message id of each request sent and not yet answered by its
    /// taker's application, by its number.
    asked: BTreeMap<u64, uuid::Uuid>,
    /// How many of them are kept. A peer that takes requests and never
    /// answers them cannot make this end keep more: beyond it the
    /// earliest is forgotten, and its answer, should it come, reaches
    /// nobody.
    asked_most: usize,
}

impl Unacknowledged {
    /// A record of at most `most` deliveries awaiting their answers, and
    /// of at most `asked_most` requests awaiting their takers' answers.
    #[must_use]
    pub fn new(most: usize, asked_most: usize) -> Self {
        Self { first: 1, awaited: VecDeque::new(), most, asked: BTreeMap::new(), asked_most }
    }

    /// The number of the last delivery sent; zero before the first.
    fn last(&self) -> u64 {
        self.first - 1 + self.awaited.len() as u64
    }

    /// Whether as many deliveries as the record is for await an answer.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.awaited.len() >= self.most
    }

    /// The delivery carrying `message_id` is being sent, next in order;
    /// its number. The sender sends none while the record
    /// [is full](Self::is_full). One that `asks` is a request: it is kept
    /// until its taker's answer as well ([`Self::answered`]).
    pub fn sent(&mut self, message_id: uuid::Uuid, asks: bool) -> u64 {
        self.awaited.push_back(Some(message_id));
        let number = self.last();
        if asks {
            self.asked.insert(number, message_id);
            if self.asked.len() > self.asked_most {
                self.asked.pop_first();
            }
        }
        number
    }

    /// The peer's application answered the request sent as delivery
    /// `number` (a reply or a rejection): its message id, or `None` when
    /// that delivery awaits no answer (it was no request, was answered
    /// or refused before, or is kept no longer). A request is answered
    /// once: its id is given once.
    ///
    /// # Errors
    ///
    /// `NeverSent` for a number no delivery of this end's has: zero, or
    /// beyond the last sent.
    pub fn answered(&mut self, number: u64) -> Result<Option<uuid::Uuid>, NeverSent> {
        self.sent_number(number)?;
        if number == 0 {
            return Err(NeverSent { number, last: self.last() });
        }
        Ok(self.asked.remove(&number))
    }

    /// The peer acknowledged every delivery through `through`: the message
    /// ids it settles, oldest first. An acknowledgement of deliveries
    /// already answered settles none.
    ///
    /// # Errors
    ///
    /// `NeverSent` for a number beyond the last delivery sent.
    pub fn acknowledged(&mut self, through: u64) -> Result<Acknowledged<'_>, NeverSent> {
        self.sent_number(through)?;
        Ok(Acknowledged { deliveries: self, through })
    }

    /// The peer refused delivery `number`: its message id, or `None` when
    /// it was already answered.
    ///
    /// # Errors
    ///
    /// `NeverSent` for a number beyond the last delivery sent.
    pub fn refused(&mut self, number: u64) -> Result<Option<uuid::Uuid>, NeverSent> {
        self.sent_number(number)?;
        // A request refused was not taken: no answer to it is owed.
        self.asked.remove(&number);
        let refused = number
            .checked_sub(self.first)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| self.awaited.get_mut(index))
            .and_then(Option::take);
        // Refused deliveries at the front await nothing more.
        while matches!(self.awaited.front(), Some(None)) {
            self.awaited.pop_front();
            self.first += 1;
        }
        Ok(refused)
    }

    fn sent_number(&self, number: u64) -> Result<(), NeverSent> {
        let last = self.last();
        if number > last { Err(NeverSent { number, last }) } else { Ok(()) }
    }
}

/// The message ids an acknowledgement settles
/// ([`Unacknowledged::acknowledged`]). Every delivery it covers is settled
/// when this is dropped, whether or not its id was taken.
pub struct Acknowledged<'record> {
    deliveries: &'record mut Unacknowledged,
    through: u64,
}

impl Iterator for Acknowledged<'_> {
    type Item = uuid::Uuid;

    fn next(&mut self) -> Option<uuid::Uuid> {
        while self.deliveries.first <= self.through {
            let settled = self.deliveries.awaited.pop_front()?;
            self.deliveries.first += 1;
            if settled.is_some() {
                return settled;
            }
        }
        None
    }
}

impl Drop for Acknowledged<'_> {
    fn drop(&mut self) {
        self.for_each(drop);
    }
}

/// A receiver's count of the deliveries its peer has sent, and what it
/// owes of acknowledgement for those its application took.
#[derive(Debug, Default)]
pub struct Received {
    count: u64,
    /// The last delivery taken and not yet acknowledged.
    owed: Option<NonZeroU64>,
    /// Through which delivery an acknowledgement has been sent.
    acknowledged: u64,
}

impl Received {
    /// A delivery arrived: its number.
    pub fn arrived(&mut self) -> NonZeroU64 {
        self.count += 1;
        NonZeroU64::new(self.count).expect("a count just raised is not zero")
    }

    /// The application took delivery `number`: it is owed an
    /// acknowledgement.
    pub fn taken(&mut self, number: NonZeroU64) {
        self.owed = Some(number);
    }

    /// How many deliveries the acknowledgement owed would answer; zero
    /// when none is owed.
    #[must_use]
    pub fn owed(&self) -> u64 {
        self.owed.map_or(0, |through| through.get() - self.acknowledged)
    }

    /// The number to acknowledge through, when an acknowledgement is
    /// owed: it is owed no longer.
    pub fn acknowledge(&mut self) -> Option<NonZeroU64> {
        let through = self.owed.take()?;
        self.acknowledged = through.get();
        Some(through)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> uuid::Uuid {
        uuid::Uuid::from_u128(n)
    }

    /// A record with deliveries 1..=`count` sent, carrying ids 1..=`count`.
    fn sent(count: u64) -> Unacknowledged {
        let mut record = Unacknowledged::new(64, 64);
        for number in 1..=count {
            assert_eq!(record.sent(id(u128::from(number)), false), number);
        }
        record
    }

    #[test]
    fn a_request_is_answered_once_by_its_number_and_a_number_never_sent_is_known() {
        let mut record = Unacknowledged::new(64, 64);
        record.sent(id(1), false);
        record.sent(id(2), true);
        record.sent(id(3), true);
        // Acknowledged (taken) is not answered: the request still awaits
        // its taker's answer.
        drop(record.acknowledged(3).unwrap());
        assert_eq!(record.answered(1), Ok(None), "a notification asks nothing");
        assert_eq!(record.answered(3), Ok(Some(id(3))), "answers come in any order");
        assert_eq!(record.answered(3), Ok(None), "answered once");
        assert_eq!(record.answered(2), Ok(Some(id(2))));
        assert_eq!(record.answered(4), Err(NeverSent { number: 4, last: 3 }));
        assert_eq!(record.answered(0), Err(NeverSent { number: 0, last: 3 }), "no delivery is numbered zero");
    }

    #[test]
    fn a_request_refused_is_owed_no_answer() {
        let mut record = Unacknowledged::new(64, 64);
        record.sent(id(1), true);
        assert_eq!(record.refused(1), Ok(Some(id(1))));
        assert_eq!(record.answered(1), Ok(None));
    }

    #[test]
    fn requests_kept_for_their_answers_are_bounded_earliest_forgotten_first() {
        let mut record = Unacknowledged::new(64, 2);
        for number in 1..=3 {
            record.sent(id(number), true);
        }
        assert_eq!(record.answered(1), Ok(None), "kept no longer: its answer reaches nobody, and is no error");
        assert_eq!(record.answered(2), Ok(Some(id(2))));
        assert_eq!(record.answered(3), Ok(Some(id(3))));
    }

    #[test]
    fn one_acknowledgement_settles_every_delivery_through_its_number() {
        let mut record = sent(5);
        assert_eq!(record.acknowledged(3).unwrap().collect::<Vec<_>>(), [id(1), id(2), id(3)]);
        // An acknowledgement of what is already answered settles nothing.
        assert_eq!(record.acknowledged(2).unwrap().count(), 0);
        assert_eq!(record.acknowledged(5).unwrap().collect::<Vec<_>>(), [id(4), id(5)]);
        assert_eq!(record.sent(id(6), false), 6, "numbers go on from the last");
    }

    #[test]
    fn a_refused_delivery_is_settled_by_its_refusal_and_not_by_a_later_acknowledgement() {
        let mut record = sent(4);
        assert_eq!(record.refused(2), Ok(Some(id(2))));
        assert_eq!(record.refused(2), Ok(None), "refused once");
        // The acknowledgement through 4 passes over the refused delivery.
        assert_eq!(record.acknowledged(4).unwrap().collect::<Vec<_>>(), [id(1), id(3), id(4)]);
        assert_eq!(record.refused(1), Ok(None), "an answered delivery is not refused after");
    }

    #[test]
    fn an_answer_for_a_delivery_never_sent_is_refused_and_settles_nothing() {
        let mut record = sent(2);
        assert_eq!(record.acknowledged(3).err(), Some(NeverSent { number: 3, last: 2 }));
        assert_eq!(record.refused(9), Err(NeverSent { number: 9, last: 2 }));
        assert_eq!(record.acknowledged(2).unwrap().count(), 2);
    }

    #[test]
    fn an_acknowledgement_dropped_untaken_still_settles_what_it_covers() {
        let mut record = sent(3);
        drop(record.acknowledged(2).unwrap());
        assert_eq!(record.acknowledged(3).unwrap().collect::<Vec<_>>(), [id(3)]);
    }

    #[test]
    fn an_answer_of_either_kind_makes_room_in_a_full_record() {
        let mut record = Unacknowledged::new(2, 2);
        record.sent(id(1), false);
        assert!(!record.is_full());
        record.sent(id(2), false);
        assert!(record.is_full());
        // A refusal of the newest leaves the oldest awaited: no room yet
        // is made by it, since the record holds every delivery from the
        // oldest unanswered.
        record.refused(2).unwrap();
        assert!(record.is_full());
        // Refusals alone make room once the oldest is answered: nothing
        // waits behind them for an acknowledgement.
        record.refused(1).unwrap();
        assert!(!record.is_full());
        assert_eq!(record.sent(id(3), false), 3);
        assert_eq!(record.sent(id(4), false), 4);
        assert!(record.is_full());
        drop(record.acknowledged(3).unwrap());
        assert!(!record.is_full());
    }

    #[test]
    fn a_receiver_owes_one_acknowledgement_for_all_it_took() {
        let mut received = Received::default();
        assert_eq!((received.owed(), received.acknowledge()), (0, None));
        let (first, second, third) = (received.arrived(), received.arrived(), received.arrived());
        received.taken(first);
        // The second is refused: it is answered by its refusal.
        received.taken(third);
        assert_eq!((second.get(), received.owed()), (2, 3));
        assert_eq!(received.acknowledge(), NonZeroU64::new(3));
        assert_eq!((received.owed(), received.acknowledge()), (0, None));
        let fourth = received.arrived();
        received.taken(fourth);
        assert_eq!((received.owed(), received.acknowledge()), (1, NonZeroU64::new(4)));
    }

    #[test]
    fn only_requests_notifications_and_publishes_are_deliveries() {
        let deliveries: Vec<FrameType> = FrameType::all().filter(|frame| is_delivery(*frame)).collect();
        assert_eq!(
            deliveries,
            [DatagramKind::Request, DatagramKind::Notify, DatagramKind::Publish].map(FrameType::Datagram)
        );
    }
}
