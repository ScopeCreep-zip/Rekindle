//! DATAGRAM_REJECT handler: a request of ours the peer took is not
//! answered: its application refused it, let go of it, or had not
//! answered at the reply time this end stated.

use crate::v4::codec::datagram::reject as codec;
use crate::v4::handlers::channel::deliveries::Unacknowledged;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Settle the request the rejection names and tell the application which
/// message of ours that was, and why. A rejection of a request already
/// answered, or one this end keeps no longer, reaches nobody.
///
/// # Errors
///
/// `Codec` for a payload that is no REJECT; `DeliveryUnknown`
/// (session-fatal) for one naming a delivery this end never sent.
pub fn handle(
    unacknowledged: &mut Unacknowledged,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let reject = codec::decode(payload)?;
    if let Some(request) = unacknowledged.answered(reject.delivery)? {
        router.on_reject(info, request, reject.reason_code, reject.detail.as_str());
    } else {
        tracing::debug!(
            conn_id = info.conn_id, delivery = reject.delivery, reason = ?reject.reason_code,
            "a rejection of no request awaiting an answer: dropped"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::MockRouter;
    use crate::v4::codec::Detail;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::v4::wire::failure::FailureCode;

    fn reject(delivery: u64) -> Vec<u8> {
        let reject = codec::DatagramRejectPayload { reason_code: FailureCode::Application(7), delivery, detail: Detail::of("no") };
        let mut buf = Vec::new();
        codec::encode(&reject, &mut buf);
        buf
    }

    #[test]
    fn a_rejection_reaches_the_application_once_under_the_id_its_request_was_sent_as() {
        let router = MockRouter::new();
        let info = make_test_connection_info();
        let asked = uuid::Uuid::from_u128(5);
        let mut sent = Unacknowledged::new(8, 8);
        sent.sent(asked, true);

        handle(&mut sent, &*router, &info, &reject(1)).unwrap();
        handle(&mut sent, &*router, &info, &reject(1)).unwrap();

        let rejects = router.rejects.lock();
        assert_eq!(rejects.len(), 1);
        assert_eq!((rejects[0].rejected_message_id, rejects[0].reason_code, rejects[0].detail.as_str()), (asked, FailureCode::Application(7), "no"));
    }

    #[test]
    fn a_rejection_of_a_request_never_sent_ends_the_session() {
        let router = MockRouter::new();
        let mut sent = Unacknowledged::new(8, 8);
        let refused = handle(&mut sent, &*router, &make_test_connection_info(), &reject(1));
        assert!(matches!(&refused, Err(error @ HandlerError::DeliveryUnknown(_)) if error.is_session_fatal()), "{refused:?}");
        assert!(router.rejects.lock().is_empty());
    }
}
