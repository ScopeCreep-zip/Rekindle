//! The peer's requests our application has taken and not yet answered.
//!
//! Owned by the Control lane. A DATAGRAM_REQUEST is registered once the
//! application takes it (`datagram/request.rs`), under the request's
//! message id. It is settled when our answer to it leaves (the Control
//! lane's outbound path: a DATAGRAM_REPLY whose correlation id, or a
//! DATAGRAM_REJECT whose rejected message id, names it), or when the reply
//! time the requester stated has passed. The count is bounded: a peer
//! cannot hold more requests open than `max_pending`.

use std::collections::HashMap;
use std::time::Duration;

use crate::v4::clock::Instant;
use crate::v4::codec::datagram;
use crate::v4::wire::outbound::OutboundFrame;

/// The requests taken and not yet answered, by message id, each with the
/// instant from which its requester no longer waits.
pub struct PendingRequestTracker {
    requests: HashMap<uuid::Uuid, Instant>,
    max_pending: usize,
}

impl PendingRequestTracker {
    #[must_use]
    pub fn new(max_pending: usize) -> Self {
        Self { requests: HashMap::new(), max_pending }
    }

    /// Whether no further request can be taken at `now`. Requests whose
    /// reply time has passed are released first, so a full tracker holds
    /// only requests the peer still waits on.
    pub(crate) fn is_full(&mut self, now: Instant) -> bool {
        if self.requests.len() >= self.max_pending {
            self.sweep_expired(now);
        }
        self.requests.len() >= self.max_pending
    }

    /// Record the request `message_id`, taken at `now`, which its
    /// requester waits `reply_timeout_ms` for.
    pub(crate) fn register(&mut self, now: Instant, message_id: uuid::Uuid, reply_timeout_ms: u32) {
        self.requests.insert(message_id, now + Duration::from_millis(u64::from(reply_timeout_ms)));
    }

    /// Settle the request `frame` answers, when it is our answer to one.
    pub fn settle(&mut self, frame: &OutboundFrame) {
        let OutboundFrame::Datagram { kind, payload } = frame else { return };
        // A payload too short to name a request is refused by the peer's
        // decode; it answers nothing here.
        if let Ok(Some(request)) = datagram::answered(*kind, payload) {
            self.requests.remove(&request);
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.requests.len()
    }

    /// Release every request whose reply time has passed at `now`.
    pub(crate) fn sweep_expired(&mut self, now: Instant) {
        self.requests.retain(|_, deadline| *deadline > now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::codec::datagram::{reject, reply};
    use crate::v4::wire::failure::FailureCode;
    use crate::v4::wire::frame_kind::DatagramKind;
    use crate::v4::wire::outbound::Payload;

    const START: Instant = Instant::from_nanos(1_000);
    const LONG_MS: u32 = 60_000;

    fn reply_to(request: uuid::Uuid) -> OutboundFrame {
        let reply = reply::DatagramReplyPayload {
            message_id: uuid::Uuid::from_u128(100),
            correlation_id: request,
            status_phase: 3,
            application_payload: &[],
            status_reason: "",
            status_message: "",
            conditions: &[],
        };
        let payload = Payload::try_write(|buf| reply::encode(&reply, buf)).expect("a small reply encodes");
        OutboundFrame::Datagram { kind: DatagramKind::Reply, payload }
    }

    #[test]
    fn our_reply_or_reject_settles_the_request_it_answers() {
        let (first, second) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        let mut tracker = PendingRequestTracker::new(2);
        tracker.register(START, first, LONG_MS);
        tracker.register(START, second, LONG_MS);
        assert!(tracker.is_full(START));

        tracker.settle(&reply_to(first));
        assert_eq!(tracker.count(), 1);
        let reject = reject::DatagramRejectPayload {
            reason_code: FailureCode::RouteDenied,
            rejected_message_id: second,
            detail: String::new(),
        };
        let payload = Payload::try_write(|buf| reject::encode(&reject, buf)).expect("a small reject encodes");
        tracker.settle(&OutboundFrame::Datagram { kind: DatagramKind::Reject, payload });
        assert_eq!(tracker.count(), 0);
    }

    #[test]
    fn an_answer_to_another_request_settles_nothing() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, uuid::Uuid::from_u128(1), LONG_MS);
        tracker.settle(&reply_to(uuid::Uuid::from_u128(2)));
        assert!(tracker.is_full(START));
    }

    #[test]
    fn a_request_holds_its_place_until_its_reply_time_and_not_after() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, uuid::Uuid::from_u128(1), 250);
        let reply_time = START + Duration::from_millis(250);
        assert!(tracker.is_full(Instant::from_nanos(reply_time.as_nanos() - 1)), "one nanosecond before its reply time");
        assert!(!tracker.is_full(reply_time), "at its reply time the requester no longer waits");
        assert_eq!(tracker.count(), 0);
    }

    #[test]
    fn a_request_with_no_reply_time_holds_no_place() {
        let mut tracker = PendingRequestTracker::new(1);
        tracker.register(START, uuid::Uuid::from_u128(1), 0);
        assert!(!tracker.is_full(START));
        assert_eq!(tracker.count(), 0);
    }
}
