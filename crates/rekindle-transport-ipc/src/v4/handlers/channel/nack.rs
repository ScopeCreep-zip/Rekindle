//! CHANNEL_NACK handler: the peer refused a frame of ours.

use crate::v4::codec::channel::nack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// Tell the application which message the peer refused and why. A NACK of a
/// frame that carries no message id (the nil id) has no sender waiting on
/// it and is logged.
pub fn handle(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let nack = codec::decode(payload)?;
    if nack.rejected_message_id.is_nil() {
        tracing::warn!(
            conn_id = info.conn_id,
            reason = ?nack.reason_code,
            session_seq = nack.session_seq_rejected,
            detail = %nack.detail,
            "peer refused a frame of ours"
        );
    } else {
        router.on_reject(info, nack.rejected_message_id, nack.reason_code, &nack.detail);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::dispatch::test_helpers::make_test_connection_info;
    use crate::fixture::MockRouter;
    use crate::v4::wire::failure::FailureCode;

    fn nack(rejected_message_id: uuid::Uuid) -> Vec<u8> {
        let nack = codec::NackPayload {
            reason_code: FailureCode::BackpressureExhausted,
            rejected_message_id,
            session_seq_rejected: 4,
            detail: "full".to_owned(),
        };
        let mut buf = Vec::new();
        codec::encode(&nack, &mut buf).expect("a small nack encodes");
        buf
    }

    #[test]
    fn a_refused_message_reaches_the_application_with_the_peers_reason() {
        let router = MockRouter::new();
        let id = uuid::Uuid::from_u128(5);
        handle(&*router, &make_test_connection_info(), &nack(id)).unwrap();
        let rejects = router.rejects.lock();
        assert_eq!(rejects.len(), 1);
        assert_eq!(rejects[0].rejected_message_id, id);
        assert_eq!(rejects[0].reason_code, FailureCode::BackpressureExhausted);
        assert_eq!(rejects[0].detail, "full");
    }

    #[test]
    fn a_refusal_naming_no_message_is_not_delivered() {
        let router = MockRouter::new();
        handle(&*router, &make_test_connection_info(), &nack(uuid::Uuid::nil())).unwrap();
        assert!(router.rejects.lock().is_empty());
    }
}
