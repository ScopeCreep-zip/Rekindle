//! CHANNEL_NACK handler: the peer refused a frame of ours.

use crate::v4::codec::channel::nack as codec;
use crate::v4::handlers::channel::deliveries::Unacknowledged;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Settle the delivery the peer refused and tell the application which
/// message that was and why. A refusal of a frame that is no delivery has
/// no sender waiting on it and is logged, as is one of a delivery already
/// answered.
///
/// # Errors
///
/// `Codec` for a payload that is no NACK; `DeliveryUnknown`
/// (session-fatal) for one naming a delivery this end never sent.
pub fn handle(
    unacknowledged: &mut Unacknowledged,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let nack = codec::decode(payload)?;
    let refused = match nack.delivery {
        Some(number) => unacknowledged.refused(number.get())?,
        None => None,
    };
    // A delivery its sender made too short to carry an id is recorded
    // under the nil id: no message of the application's is named by it.
    if let Some(message_id) = refused.filter(|message_id| !message_id.is_nil()) {
        router.on_reject(info, message_id, nack.reason_code, nack.detail.as_str());
    } else {
        tracing::warn!(
            conn_id = info.conn_id,
            reason = ?nack.reason_code,
            delivery = ?nack.delivery,
            refused = ?nack.refused,
            detail = %nack.detail,
            "peer refused a frame of ours"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::codec::channel::error::Cause;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::failure::FailureCode;
    use crate::v4::wire::frame_kind::{DatagramKind, FrameType};

    fn nack(delivery: u64) -> Vec<u8> {
        let nack = codec::NackPayload {
            reason_code: FailureCode::BackpressureExhausted,
            delivery: std::num::NonZeroU64::new(delivery),
            refused: Cause { session_seq: 4, frame: Some(FrameType::Datagram(DatagramKind::Request)) },
            detail: crate::v4::codec::Detail::of("full"),
        };
        let mut buf = Vec::new();
        codec::encode(&nack, &mut buf);
        buf
    }

    #[test]
    fn a_refused_delivery_reaches_the_application_once_with_the_peers_reason() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let id = uuid::Uuid::from_u128(5);
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(id, true);
        handle(&mut sent, &*router, &info, &nack(1)).unwrap();
        // Refused again: already answered, the application is not told twice.
        handle(&mut sent, &*router, &info, &nack(1)).unwrap();
        let rejects = router.rejects.lock();
        assert_eq!(rejects.len(), 1);
        assert_eq!(rejects[0].rejected_message_id, id);
        assert_eq!(rejects[0].reason_code, FailureCode::BackpressureExhausted);
        assert_eq!(rejects[0].detail, "full");
    }

    #[test]
    fn a_refusal_of_a_frame_that_is_no_delivery_is_not_delivered() {
        let router = MockRouter::new();
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(uuid::Uuid::from_u128(5), false);
        handle(&mut sent, &*router, &make_test_connection_info(), &nack(0)).unwrap();
        assert!(router.rejects.lock().is_empty());
        // The delivery outstanding is still awaited.
        assert_eq!(sent.acknowledged(1).unwrap().count(), 1);
    }

    #[test]
    fn a_refusal_of_what_was_never_sent_ends_the_session() {
        let router = MockRouter::new();
        let mut sent = Unacknowledged::new(8, 8);
        let refused = handle(&mut sent, &*router, &make_test_connection_info(), &nack(1));
        assert!(matches!(&refused, Err(error @ HandlerError::DeliveryUnknown(_)) if error.is_session_fatal()), "{refused:?}");
    }
}
