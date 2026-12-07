//! The peer's requests our application has taken and not yet answered.
//!
//! The tracker is owned by the Control lane. A DATAGRAM_REQUEST is
//! registered once the application takes it (`datagram/request.rs`), under
//! its delivery number (`deliveries`), which is what its answer names. It
//! is settled when our answer to it leaves (the Control lane's outbound
//! path: a DATAGRAM_REPLY or DATAGRAM_REJECT naming it), or at the reply
//! time the requester stated, when the lane answers for the application
//! that has not (`FailureCode::ReplyTimeout`). Every request taken is
//! therefore answered once, by this end, within the time its requester
//! waits. The count is bounded: a peer cannot hold more requests open
//! than `max_pending`.

use std::collections::{BTreeSet, HashMap};
use std::num::NonZeroU64;
use std::ops::Bound;
use std::time::Duration;

use crate::v4::clock::Instant;
use crate::v4::codec::datagram::{reject, reply};
use crate::v4::wire::frame_kind::DatagramKind;
use crate::v4::wire::outbound::OutboundFrame;

/// An answer names a request, by its delivery number, that this end does
/// not owe an answer to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unasked(pub u64);

/// The requests taken and not yet answered, by delivery number, each with
/// the instant from which its requester no longer waits.
pub struct PendingRequestTracker {
    requests: HashMap<u64, Instant>,
    /// The same requests in the order their reply times come.
    by_reply_time: BTreeSet<(Instant, u64)>,
    max_pending: usize,
}

impl PendingRequestTracker {
    #[must_use]
    pub fn new(max_pending: usize) -> Self {
        Self { requests: HashMap::new(), by_reply_time: BTreeSet::new(), max_pending }
    }

    /// Whether no further request can be taken at `now`: as many as the
    /// tracker is for are held whose requesters still wait. One at or past
    /// its reply time holds no place, whether or not the lane has answered
    /// for it yet.
    pub(crate) fn is_full(&self, now: Instant) -> bool {
        self.requests.len() >= self.max_pending
            && self.by_reply_time.range((Bound::Excluded((now, u64::MAX)), Bound::Unbounded)).count() >= self.max_pending
    }

    /// Record the request the peer sent as its delivery `request`, taken
    /// at `now`, which its requester waits `reply_timeout_ms` for.
    pub(crate) fn register(&mut self, now: Instant, request: NonZeroU64, reply_timeout_ms: u32) {
        let reply_time = now + Duration::from_millis(u64::from(reply_timeout_ms));
        if let Some(before) = self.requests.insert(request.get(), reply_time) {
            self.by_reply_time.remove(&(before, request.get()));
        }
        self.by_reply_time.insert((reply_time, request.get()));
    }

    /// The request `request` is owed no answer after all: its application
    /// did not take it.
    pub(crate) fn forget(&mut self, request: NonZeroU64) {
        if let Some(reply_time) = self.requests.remove(&request.get()) {
            self.by_reply_time.remove(&(reply_time, request.get()));
        }
    }

    /// Settle the request `frame` answers, when it is an answer: the
    /// request's place is free, and the answer is this end's to send.
    ///
    /// # Errors
    ///
    /// [`Unasked`] for an answer to a request this end does not owe one at
    /// `now`: never made by the peer, answered already, or at or past the
    /// reply time its requester stated. Such a frame is not sent.
    pub fn settle(&mut self, now: Instant, frame: &OutboundFrame) -> Result<(), Unasked> {
        let answered = match frame {
            OutboundFrame::Datagram { kind: DatagramKind::Reply, payload } => reply::decode(payload).map(|answer| answer.delivery),
            OutboundFrame::Datagram { kind: DatagramKind::Reject, payload } => reject::decode(payload).map(|refusal| refusal.delivery),
            // No answer.
            _ => return Ok(()),
        };
        // A payload that is no answer of its kind names no request: the
        // peer's decode refuses it.
        let Ok(request) = answered else { return Ok(()) };
        // Owed while its requester waits: at its reply time it is owed no
        // longer, whether or not the lane has answered for it yet.
        match self.requests.remove(&request) {
            Some(reply_time) => {
                self.by_reply_time.remove(&(reply_time, request));
                if reply_time > now { Ok(()) } else { Err(Unasked(request)) }
            }
            None => Err(Unasked(request)),
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.requests.len()
    }

    /// When the earliest reply time of a request held comes.
    #[must_use]
    pub fn next_reply_time(&self) -> Option<Instant> {
        self.by_reply_time.first().map(|(reply_time, _)| *reply_time)
    }

    /// The next request whose reply time has come at `now`, which is held
    /// no longer: the lane answers it for the application that has not.
    /// `None` when none has.
    pub(crate) fn unanswered(&mut self, now: Instant) -> Option<NonZeroU64> {
        let (reply_time, request) = *self.by_reply_time.first()?;
        if reply_time > now {
            return None;
        }
        self.by_reply_time.pop_first();
        self.requests.remove(&request);
        NonZeroU64::new(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::failure::FailureCode;

    const START: Instant = Instant::from_nanos(1_000);
    const LONG_MS: u32 = 60_000;

    fn request(number: u64) -> NonZeroU64 {
        NonZeroU64::new(number).expect("a delivery's number is not zero")
    }

    fn reply_to(number: u64) -> OutboundFrame {
        OutboundFrame::reply(request(number), 3, &[])
    }

    #[test]
    fn our_reply_or_reject_settles_the_request_it_answers() {
        let mut tracker = PendingRequestTracker::new(2);
        tracker.register(START, request(1), LONG_MS);
        tracker.register(START, request(2), LONG_MS);
        assert!(tracker.is_full(START));

        assert_eq!(tracker.settle(START, &reply_to(1)), Ok(()));
        assert_eq!(tracker.count(), 1);
        assert_eq!(tracker.settle(START, &OutboundFrame::reject(request(2), FailureCode::RouteDenied, "")), Ok(()));
        assert_eq!((tracker.count(), tracker.next_reply_time()), (0, None));
    }

    #[test]
    fn an_answer_at_or_after_its_requests_reply_time_is_owed_no_longer() {
        let mut tracker = PendingRequestTracker::new(2);
        tracker.register(START, request(1), 250);
        tracker.register(START, request(2), 250);
        let reply_time = START + Duration::from_millis(250);

        assert_eq!(tracker.settle(Instant::from_nanos(reply_time.as_nanos() - 1), &reply_to(2)), Ok(()));
        // The lane has not answered for it yet: it is still held, and not
        // owed.
        assert_eq!(tracker.settle(reply_time, &reply_to(1)), Err(Unasked(1)));
        assert_eq!(tracker.count(), 0, "its place is free either way");
    }

    #[test]
    fn an_answer_to_a_request_not_owed_one_is_unasked_and_settles_nothing() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, request(1), LONG_MS);
        assert_eq!(tracker.settle(START, &reply_to(2)), Err(Unasked(2)));
        assert!(tracker.is_full(START));
        // Answered once: a second answer to it is owed no longer.
        assert_eq!(tracker.settle(START, &reply_to(1)), Ok(()));
        assert_eq!(tracker.settle(START, &reply_to(1)), Err(Unasked(1)));
        // What is no answer is nobody's to refuse.
        let told = OutboundFrame::notify(uuid::Uuid::from_u128(2), crate::v4::wire::clearance::Clearance::Internal, b"");
        assert_eq!(tracker.settle(START, &told), Ok(()));
    }

    #[test]
    fn a_request_not_taken_is_owed_no_answer() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, request(1), LONG_MS);
        tracker.forget(request(1));
        assert_eq!((tracker.count(), tracker.next_reply_time()), (0, None));
        assert_eq!(tracker.settle(START, &reply_to(1)), Err(Unasked(1)));
    }

    #[test]
    fn a_request_holds_its_place_until_its_reply_time_and_not_after() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, request(1), 250);
        let reply_time = START + Duration::from_millis(250);
        assert!(tracker.is_full(Instant::from_nanos(reply_time.as_nanos() - 1)), "one nanosecond before its reply time");
        assert!(!tracker.is_full(reply_time), "at its reply time the requester no longer waits");
    }

    #[test]
    fn requests_unanswered_at_their_reply_times_are_given_up_in_the_order_of_those_times() {
        let mut tracker = PendingRequestTracker::new(4);
        tracker.register(START, request(1), 500);
        tracker.register(START, request(2), 250);
        tracker.register(START, request(3), LONG_MS);
        let first = START + Duration::from_millis(250);
        assert_eq!(tracker.next_reply_time(), Some(first));
        assert_eq!(tracker.unanswered(Instant::from_nanos(first.as_nanos() - 1)), None, "its requester still waits");

        let later = START + Duration::from_millis(500);
        assert_eq!(tracker.unanswered(later), Some(request(2)));
        assert_eq!(tracker.unanswered(later), Some(request(1)));
        assert_eq!(tracker.unanswered(later), None);
        assert_eq!((tracker.count(), tracker.next_reply_time()), (1, Some(START + Duration::from_millis(u64::from(LONG_MS)))));
        // Given up for it, the application's own answer is owed no longer.
        assert_eq!(tracker.settle(later, &reply_to(2)), Err(Unasked(2)));
    }

    #[test]
    fn a_request_with_no_reply_time_holds_no_place_and_is_given_up_at_once() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, request(1), 0);
        assert!(!tracker.is_full(START));
        assert_eq!(tracker.unanswered(START), Some(request(1)));
    }
}
