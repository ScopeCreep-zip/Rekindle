//! DATAGRAM_REPLY handler: the peer's answer to a request of ours.

use bytes::Bytes;

use crate::v4::codec::datagram::reply as codec;
use crate::v4::handlers::channel::deliveries::Unacknowledged;
use crate::v4::handlers::stream::transfer::Bodies;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Settle the request the reply answers and hand the answer to the
/// application's router, naming the request by the message id this end
/// sent it under. Its payload is a view of the frame's buffer, or the
/// body sent ahead of it (`bodies`). A reply to a request already
/// answered, or one this end keeps no longer, reaches nobody, and the
/// body it names is held no longer.
///
/// The request is answered either way: a reply naming a body this end
/// does not hold is the request's rejection (`TransferIdUnknown`), told
/// as one, so its asker does not wait out its time on an answer that
/// cannot be given it.
///
/// # Errors
///
/// `Codec` for a payload that is no REPLY; `DeliveryUnknown`
/// (session-fatal) for one naming a delivery this end never sent.
pub fn handle(
    unacknowledged: &mut Unacknowledged,
    bodies: &Bodies,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let reply = codec::decode(payload)?;
    let Some(request) = unacknowledged.answered(reply.delivery)? else {
        tracing::debug!(conn_id = info.conn_id, delivery = reply.delivery, "a reply to no request awaiting one: dropped");
        if let Some(sent_ahead) = reply.body.transfer() {
            bodies.forget(sent_ahead);
        }
        return Ok(());
    };
    match bodies.payload(payload, reply.body) {
        Ok(answer) => router.on_reply(info, reply.message_id, request, reply.status_phase, answer),
        Err(error) => {
            tracing::warn!(conn_id = info.conn_id, delivery = reply.delivery, %error, "a reply naming a body not held: its request is rejected");
            router.on_reject(info, request, error.failure_code(), "the reply names a body its asker does not hold");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::codec::datagram::Body;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::failure::FailureCode;

    fn reply_of(delivery: u64, body: Body<'_>) -> Bytes {
        let reply = codec::DatagramReplyPayload { message_id: uuid::Uuid::from_u128(99), delivery, status_phase: 3, body };
        let mut buf = Vec::new();
        codec::encode(&reply, &mut buf);
        buf.into()
    }

    fn reply(delivery: u64) -> Bytes {
        reply_of(delivery, Body::Inline(b"answer"))
    }

    #[test]
    fn a_reply_naming_a_body_sent_ahead_answers_with_it_and_one_naming_none_held_rejects_its_request() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let bodies = Bodies::default();
        let (first, second, third) = (uuid::Uuid::from_u128(5), uuid::Uuid::from_u128(6), uuid::Uuid::from_u128(7));
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(first, true);
        sent.sent(second, true);
        sent.sent(third, true);

        let sent_ahead = uuid::Uuid::from_u128(0xB0D7);
        bodies.held_whole_for_test(sent_ahead, b"an answer at length");
        handle(&mut sent, &bodies, &*router, &info, &reply_of(1, Body::Transfer(sent_ahead))).unwrap();
        {
            let replies = router.replies.lock();
            assert_eq!((replies[0].correlation_id, &replies[0].payload[..]), (first, &b"an answer at length"[..]));
        }

        // No body held under that id now: the second request is answered
        // all the same, by its rejection.
        handle(&mut sent, &bodies, &*router, &info, &reply_of(2, Body::Transfer(sent_ahead))).unwrap();
        {
            let rejects = router.rejects.lock();
            assert_eq!((rejects.len(), rejects[0].rejected_message_id, rejects[0].reason_code), (1, second, FailureCode::TransferIdUnknown));
        }
        assert_eq!(router.replies.lock().len(), 1);

        // A second answer to the first request reaches nobody, and the
        // body it names is held no longer.
        let orphan = uuid::Uuid::from_u128(0xDEAD);
        bodies.held_whole_for_test(orphan, b"nobody's");
        handle(&mut sent, &bodies, &*router, &info, &reply_of(1, Body::Transfer(orphan))).unwrap();
        assert!(!bodies.forget(orphan));
        assert_eq!(router.replies.lock().len(), 1);
    }

    #[test]
    fn a_reply_reaches_the_application_once_under_the_id_its_request_was_sent_as() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let bodies = Bodies::default();
        let asked = uuid::Uuid::from_u128(5);
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(uuid::Uuid::from_u128(4), false);
        sent.sent(asked, true);

        handle(&mut sent, &bodies, &*router, &info, &reply(2)).unwrap();
        // Answered once: a second answer to it settles nothing.
        handle(&mut sent, &bodies, &*router, &info, &reply(2)).unwrap();
        // The first delivery asked nothing: an answer to it settles nothing.
        handle(&mut sent, &bodies, &*router, &info, &reply(1)).unwrap();

        let replies = router.replies.lock();
        assert_eq!(replies.len(), 1);
        assert_eq!((replies[0].correlation_id, replies[0].status_phase, &replies[0].payload[..]), (asked, 3, &b"answer"[..]));
    }

    #[test]
    fn a_reply_to_a_request_never_sent_ends_the_session() {
        let router = MockRouter::new();
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(uuid::Uuid::from_u128(5), true);
        for never_sent in [2, 0, u64::MAX] {
            let refused = handle(&mut sent, &Bodies::default(), &*router, &make_test_connection_info(), &reply(never_sent));
            assert!(matches!(&refused, Err(error @ HandlerError::DeliveryUnknown(_)) if error.is_session_fatal()), "{never_sent}: {refused:?}");
        }
        assert!(router.replies.lock().is_empty());
    }
}
