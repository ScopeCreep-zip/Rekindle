//! DATAGRAM_PUBLISH handler: an event the peer published to this end.
//!
//! The peer publishes an event to this end only because a subscription of
//! this end's asked for its topic, and it evaluated that subscription's
//! conditions before sending (`topics::Publisher`). What the event is for
//! is therefore the subscriber's to say: the application is handed the
//! topic, the event's sequence on it, and the payload, and matches them to
//! the subscriptions it holds.

use bytes::Bytes;

use crate::v4::codec::datagram::publish as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::clearance::Clearance;

/// Hand the event to the application. Returning `Ok` is what acknowledges
/// it (`channel::deliveries`).
///
/// # Errors
///
/// Why the event is refused: undecodable, above the session's clearance,
/// or not taken by the application.
pub fn handle(
    agreed_clearance: Clearance,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let publish = codec::decode(payload)?;

    // A publisher may only emit at or below the clearance its session agreed.
    if publish.sender_clearance > agreed_clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    let event = payload.slice_ref(publish.application_payload);
    router.on_publish(info, &publish.topic_hash, publish.event_seq, publish.sender_clearance, event)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::failure::FailureCode;

    const TOPIC: [u8; 32] = [7; 32];

    fn publish(topic_hash: [u8; 32]) -> Bytes {
        let publish = codec::DatagramPublishPayload {
            message_id: uuid::Uuid::from_u128(3),
            topic_hash,
            event_seq: 11,
            event_timestamp_ns: 0,
            sender_clearance: Clearance::Internal,
            application_payload: b"event",
        };
        let mut buf = Vec::new();
        codec::encode(&publish, &mut buf);
        buf.into()
    }

    #[test]
    fn an_event_reaches_the_application_with_its_topic_and_sequence() {
        let router = MockRouter::new();
        handle(Clearance::Internal, &*router, &make_test_connection_info(), &publish(TOPIC)).unwrap();
        let delivered = router.publishes.lock();
        assert_eq!(delivered.len(), 1);
        assert_eq!((delivered[0].topic_hash, delivered[0].event_seq, &delivered[0].payload[..]), (TOPIC, 11, &b"event"[..]));
        assert_eq!(delivered[0].sender_clearance, Clearance::Internal, "with the level it was published at");
    }

    #[test]
    fn an_event_above_the_sessions_clearance_is_refused_undelivered() {
        let router = MockRouter::new();
        let refused = handle(Clearance::Public, &*router, &make_test_connection_info(), &publish(TOPIC));
        assert!(matches!(refused, Err(HandlerError::ClearanceInsufficient)), "{refused:?}");
        assert!(router.publishes.lock().is_empty());
    }

    #[test]
    fn an_event_the_application_does_not_take_is_refused_with_its_code() {
        let router = MockRouter::new();
        *router.refuse_deliveries.lock() = Some(FailureCode::RouteDenied);
        let refused = handle(Clearance::Internal, &*router, &make_test_connection_info(), &publish(TOPIC));
        assert!(matches!(refused, Err(HandlerError::Refused(FailureCode::RouteDenied))), "{refused:?}");
    }
}
