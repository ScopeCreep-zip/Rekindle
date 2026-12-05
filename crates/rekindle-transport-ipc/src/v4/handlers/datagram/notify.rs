//! DATAGRAM_NOTIFY handler.

use bytes::Bytes;

use crate::v4::codec::datagram::notify as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::outbound::OutboundFrame;

pub fn handle(
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    outbound: &mut Vec<OutboundFrame>,
    payload: &Bytes,
) -> Result<(), HandlerError> {
    let notify = codec::decode(payload)?;

    // A sender may only emit at or below the clearance its session agreed.
    if notify.sender_clearance > info.clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    // Acknowledged only once the application has taken it.
    router.on_notify(info, notify.message_id, notify.sender_clearance, payload.slice_ref(notify.application_payload))?;

    outbound.push(OutboundFrame::ack(notify.message_id));

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::fixture::MockRouter;
    use crate::v4::wire::clearance::Clearance;

    fn notify(sender_clearance: Clearance) -> Bytes {
        let notify = codec::DatagramNotifyPayload {
            message_id: uuid::Uuid::from_u128(9),
            sender_clearance,
            application_payload: b"tell",
        };
        let mut buf = Vec::new();
        codec::encode(&notify, &mut buf).expect("a small notify encodes");
        buf.into()
    }

    #[test]
    fn a_notify_above_the_sessions_clearance_is_refused_undelivered() {
        let router = MockRouter::new();
        let mut outbound = Vec::new();
        let result = handle(
            &*router, &make_test_connection_info(), &mut outbound, &notify(Clearance::Secret),
        );
        assert!(matches!(result, Err(HandlerError::ClearanceInsufficient)), "{result:?}");
        assert!(router.notifications.lock().is_empty());
        assert!(outbound.is_empty());
    }

    #[test]
    fn a_notify_at_the_sessions_clearance_is_delivered() {
        let router = MockRouter::new();
        let mut outbound = Vec::new();
        handle(&*router, &make_test_connection_info(), &mut outbound, &notify(Clearance::Internal))
            .unwrap();
        assert_eq!(router.notifications.lock().len(), 1);
        assert_eq!(outbound.len(), 1);
    }
}
