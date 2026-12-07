//! DATAGRAM_REQUEST handler: a request of the peer's, given to the
//! application with the one answer it is owed.

use std::num::NonZeroU64;

use bytes::Bytes;

use crate::v4::codec::datagram::request as codec;
use crate::v4::handlers::channel::pending_requests::PendingRequestTracker;
use crate::v4::handlers::stream::transfer::Bodies;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{Answer, Answers, ConnectionInfo, FrameRouter, Request};

/// Hand the request the peer sent as its delivery `delivery` to the
/// application, with the answer it is owed (sent through `answers` when
/// the application gives it), and count it as owed that answer. Returning
/// `Ok` is what acknowledges it (`channel::deliveries`).
///
/// # Errors
///
/// Why the request is refused: undecodable, naming a body this end does
/// not hold, above the session's clearance, beyond the requests the
/// session takes unanswered, or not taken by the application.
pub fn handle(
    pending_requests: &mut PendingRequestTracker,
    answers: &Answers,
    bodies: &Bodies,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    delivery: NonZeroU64,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let req = codec::decode(payload)?;
    // What it asks, taken from the session's held bodies when it was sent
    // ahead of this frame: taken first, so a request refused for any
    // reason below lets go of it.
    let asked = bodies.payload(payload, req.body)?;

    // A sender may only emit at or below the clearance its session agreed:
    // a peer cannot raise a request above what its admission granted.
    if req.sender_clearance > info.clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    // The instant the request is taken at: its place and its reply time
    // are both counted from it.
    let now = crate::v4::clock::now();
    if pending_requests.is_full(now) {
        return Err(HandlerError::PendingRequestsExhausted);
    }

    // Owed an answer before the application has it: an answer given
    // inside the callback is one this end owes. A request the application
    // refuses is owed none, is not acknowledged, and the peer is told
    // (CHANNEL_NACK). The application's payload is a view of the frame's
    // buffer, or the body sent ahead of it.
    pending_requests.register(now, delivery, req.reply_timeout_ms);
    let request = Request {
        message_id: req.message_id,
        sender_clearance: req.sender_clearance,
        payload: asked,
        reply_within: std::time::Duration::from_millis(u64::from(req.reply_timeout_ms)),
        answer: Answer::to(delivery, answers.clone()),
    };
    router.on_request(info, request).inspect_err(|_| pending_requests.forget(delivery))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::codec::datagram::{reject, reply, Body};
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::clearance::Clearance;
    use crate::v4::wire::failure::FailureCode;
    use crate::v4::wire::frame_kind::DatagramKind;
    use crate::v4::wire::outbound::{OutboundFrame, OutboundReceiver, OutboundSender};

    const WINDOW: u32 = 1 << 20;

    /// A session's answers and the queue they are sent on.
    fn answers() -> (Answers, OutboundReceiver) {
        let (outbound, queue) = OutboundSender::queue(WINDOW, 0);
        (Answers::from(outbound), queue)
    }

    fn request_of(sender_clearance: Clearance, body: Body<'_>) -> Bytes {
        let request = codec::DatagramRequestPayload { message_id: uuid::Uuid::from_u128(7), reply_timeout_ms: 60_000, sender_clearance, body };
        let mut buf = Vec::new();
        codec::encode(&request, &mut buf);
        buf.into()
    }

    fn request(sender_clearance: Clearance) -> Bytes {
        request_of(sender_clearance, Body::Inline(b"ask"))
    }

    /// A request whose body was sent ahead of it is given to the
    /// application as that body, once; the same request again names a
    /// body held no longer, and is refused undelivered.
    #[test]
    fn a_request_naming_a_body_sent_ahead_is_delivered_with_it_and_one_naming_none_held_is_refused() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let (answers, _queue) = answers();
        let mut pending = PendingRequestTracker::new(4);
        let bodies = Bodies::default();
        let sent_ahead = uuid::Uuid::from_u128(0xB0D7);
        bodies.held_whole_for_test(sent_ahead, b"a body larger than a frame, in spirit");
        let naming = request_of(Clearance::Internal, Body::Transfer(sent_ahead));

        handle(&mut pending, &answers, &bodies, &*router, &info, delivery(1), &naming).unwrap();
        assert_eq!(router.requests.lock()[0].payload, &b"a body larger than a frame, in spirit"[..]);

        let again = handle(&mut pending, &answers, &bodies, &*router, &info, delivery(2), &naming);
        assert!(matches!(again, Err(HandlerError::Refused(FailureCode::TransferIdUnknown))), "{again:?}");
        assert_eq!((router.requests.lock().len(), pending.count()), (1, 1));
    }

    /// A request refused before the application has it does not leave its
    /// body held.
    #[test]
    fn a_request_refused_lets_go_of_the_body_sent_ahead_of_it() {
        let router = MockRouter::new();
        let (answers, _queue) = answers();
        let mut pending = PendingRequestTracker::new(4);
        let bodies = Bodies::default();
        let sent_ahead = uuid::Uuid::from_u128(0xB0D7);
        bodies.held_whole_for_test(sent_ahead, b"above the session's clearance");
        let naming = request_of(Clearance::Confidential, Body::Transfer(sent_ahead));

        let refused = handle(&mut pending, &answers, &bodies, &*router, &make_test_connection_info(), delivery(1), &naming);
        assert!(matches!(refused, Err(HandlerError::ClearanceInsufficient)), "{refused:?}");
        assert!(!bodies.forget(sent_ahead), "held no longer");
    }

    fn delivery(number: u64) -> NonZeroU64 {
        NonZeroU64::new(number).expect("a delivery's number is not zero")
    }

    /// The one frame the application's answer queued.
    fn answer(queue: &mut OutboundReceiver) -> OutboundFrame {
        let queued = queue.queued().expect("the request was answered").frame;
        assert!(queue.queued().is_none(), "a request is answered once");
        queued
    }

    #[test]
    fn a_request_above_the_sessions_clearance_is_refused_undelivered() {
        let router = MockRouter::new();
        let info = make_test_connection_info(); // Internal
        let (answers, mut queue) = answers();
        let mut pending = PendingRequestTracker::new(4);
        let result = handle(&mut pending, &answers, &Bodies::default(), &*router, &info, delivery(1), &request(Clearance::Confidential));
        assert!(matches!(result, Err(HandlerError::ClearanceInsufficient)), "{result:?}");
        assert!(router.requests.lock().is_empty());
        assert_eq!(pending.count(), 0);
        assert!(queue.queued().is_none(), "nothing is owed a request not delivered");
    }

    #[test]
    fn a_request_at_or_below_the_sessions_clearance_is_delivered_and_its_answer_names_its_delivery() {
        for clearance in [Clearance::Internal, Clearance::Public] {
            let router = MockRouter::new();
            let info = make_test_connection_info();
            let (answers, mut queue) = answers();
            let mut pending = PendingRequestTracker::new(4);
            handle(&mut pending, &answers, &Bodies::default(), &*router, &info, delivery(5), &request(clearance)).unwrap();
            {
                let delivered = router.requests.lock();
                assert_eq!(delivered.len(), 1);
                assert_eq!(delivered[0].sender_clearance, clearance);
                assert_eq!(delivered[0].payload, &b"ask"[..]);
                assert_eq!(delivered[0].reply_within, std::time::Duration::from_secs(60), "the reply time its sender stated");
            }
            // The recording application echoes what it was asked.
            let OutboundFrame::Datagram { kind: DatagramKind::Reply, payload } = answer(&mut queue) else {
                panic!("the application's answer is a reply")
            };
            let echoed = reply::decode(&payload).unwrap();
            assert_eq!((echoed.delivery, echoed.body), (5, Body::Inline(b"ask")));
            assert_eq!(pending.count(), 1, "owed until its answer leaves");
        }
    }

    #[test]
    fn a_request_the_application_does_not_take_is_owed_no_answer() {
        let router = MockRouter::new();
        *router.refuse_deliveries.lock() = Some(FailureCode::RouteDenied);
        let (answers, mut queue) = answers();
        let mut pending = PendingRequestTracker::new(4);
        let refused =
            handle(&mut pending, &answers, &Bodies::default(), &*router, &make_test_connection_info(), delivery(1), &request(Clearance::Internal));
        assert!(matches!(refused, Err(HandlerError::Refused(FailureCode::RouteDenied))), "{refused:?}");
        assert_eq!(pending.count(), 0);
        assert!(queue.queued().is_none(), "the refusal is the session's to send, by the delivery's number");
    }

    #[test]
    fn an_answer_the_application_lets_go_of_rejects_the_request_for_it() {
        let router = MockRouter::new();
        *router.leave_requests_unanswered.lock() = true;
        let (answers, mut queue) = answers();
        let mut pending = PendingRequestTracker::new(4);
        handle(&mut pending, &answers, &Bodies::default(), &*router, &make_test_connection_info(), delivery(3), &request(Clearance::Internal)).unwrap();
        assert!(queue.queued().is_none(), "the application holds the answer");

        // It lets go of it without answering.
        drop(router.unanswered.lock().pop());
        let OutboundFrame::Datagram { kind: DatagramKind::Reject, payload } = answer(&mut queue) else {
            panic!("an answer let go of is a rejection")
        };
        let told = reject::decode(&payload).unwrap();
        assert_eq!((told.delivery, told.reason_code), (3, FailureCode::RequestUnanswered));
    }
}
