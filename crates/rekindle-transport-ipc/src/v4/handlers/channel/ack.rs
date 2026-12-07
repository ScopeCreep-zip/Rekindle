//! CHANNEL_ACK handler: the peer's application took deliveries of ours.

use crate::v4::codec::channel::ack as codec;
use crate::v4::handlers::channel::deliveries::Unacknowledged;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Settle every delivery the acknowledgement covers and tell the
/// application which messages those were. One that covers only deliveries
/// already answered settles none and tells it of none.
///
/// # Errors
///
/// `Codec` for a payload that is no ACK; `DeliveryUnknown` (session-fatal)
/// for one through a delivery this end never sent.
pub fn handle(
    unacknowledged: &mut Unacknowledged,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let ack = codec::decode(payload)?;
    let mut settled = unacknowledged.acknowledged(ack.through)?;
    router.on_ack(info, &mut settled);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;

    fn ack(through: u64) -> Vec<u8> {
        let mut buf = Vec::new();
        codec::encode(codec::AckPayload { through }, &mut buf);
        buf
    }

    #[test]
    fn one_acknowledgement_tells_the_application_of_every_message_it_settles() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let mut sent = Unacknowledged::new(8, 8);
        let ids = [1, 2, 3].map(uuid::Uuid::from_u128);
        for id in ids {
            sent.sent(id, false);
        }
        handle(&mut sent, &*router, &info, &ack(2)).unwrap();
        // Stale: it settles nothing more.
        handle(&mut sent, &*router, &info, &ack(1)).unwrap();
        handle(&mut sent, &*router, &info, &ack(3)).unwrap();
        let told: Vec<Vec<uuid::Uuid>> = router.acks.lock().iter().map(|ack| ack.message_ids.clone()).collect();
        assert_eq!(told, [ids[..2].to_vec(), Vec::new(), ids[2..].to_vec()]);
    }

    #[test]
    fn an_acknowledgement_of_what_was_never_sent_ends_the_session() {
        let router = MockRouter::new();
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(uuid::Uuid::from_u128(1), false);
        let refused = handle(&mut sent, &*router, &make_test_connection_info(), &ack(2));
        assert!(matches!(&refused, Err(error @ HandlerError::DeliveryUnknown(_)) if error.is_session_fatal()), "{refused:?}");
        assert!(router.acks.lock().is_empty());
    }
}
