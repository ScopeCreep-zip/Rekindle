//! DATAGRAM_NOTIFY handler.

use bytes::Bytes;

use crate::v4::codec::datagram::notify as codec;
use crate::v4::handlers::stream::transfer::Bodies;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Hand the notification to the application, with its payload: a view of
/// the frame's buffer, or the body sent ahead of it (`bodies`). Returning
/// `Ok` is what acknowledges it (`channel::deliveries`).
///
/// # Errors
///
/// Why the notification is refused: undecodable, naming a body this end
/// does not hold, above the session's clearance, or not taken by the
/// application.
pub fn handle(bodies: &Bodies, router: &dyn FrameRouter, info: &ConnectionInfo, payload: &Bytes) -> Result<(), HandlerError> {
    let notify = codec::decode(payload)?;
    // Taken first: a notification refused below lets go of its body.
    let told = bodies.payload(payload, notify.body)?;

    // A sender may only emit at or below the clearance its session agreed.
    if notify.sender_clearance > info.clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    router.on_notify(info, notify.message_id, notify.sender_clearance, told)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::codec::datagram::Body;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::clearance::Clearance;
    use crate::v4::wire::failure::FailureCode;

    fn notify_of(sender_clearance: Clearance, body: Body<'_>) -> Bytes {
        let notify = codec::DatagramNotifyPayload { message_id: uuid::Uuid::from_u128(9), sender_clearance, body };
        let mut buf = Vec::new();
        codec::encode(&notify, &mut buf);
        buf.into()
    }

    fn notify(sender_clearance: Clearance) -> Bytes {
        notify_of(sender_clearance, Body::Inline(b"tell"))
    }

    #[test]
    fn a_notify_above_the_sessions_clearance_is_refused_undelivered() {
        let router = MockRouter::new();
        let result = handle(&Bodies::default(), &*router, &make_test_connection_info(), &notify(Clearance::Secret));
        assert!(matches!(result, Err(HandlerError::ClearanceInsufficient)), "{result:?}");
        assert!(router.notifications.lock().is_empty());
    }

    #[test]
    fn a_notify_at_the_sessions_clearance_is_delivered() {
        let router = MockRouter::new();
        handle(&Bodies::default(), &*router, &make_test_connection_info(), &notify(Clearance::Internal)).unwrap();
        assert_eq!(router.notifications.lock().len(), 1);
    }

    #[test]
    fn a_notify_naming_a_body_sent_ahead_is_delivered_with_it_once() {
        let router = MockRouter::new();
        let bodies = Bodies::default();
        let sent_ahead = uuid::Uuid::from_u128(0xB0D7);
        bodies.held_whole_for_test(sent_ahead, b"told at length");
        let naming = notify_of(Clearance::Internal, Body::Transfer(sent_ahead));

        handle(&bodies, &*router, &make_test_connection_info(), &naming).unwrap();
        assert_eq!(router.notifications.lock()[0].payload, &b"told at length"[..]);
        let again = handle(&bodies, &*router, &make_test_connection_info(), &naming);
        assert!(matches!(again, Err(HandlerError::Refused(FailureCode::TransferIdUnknown))), "{again:?}");
        assert_eq!(router.notifications.lock().len(), 1);
    }
}
