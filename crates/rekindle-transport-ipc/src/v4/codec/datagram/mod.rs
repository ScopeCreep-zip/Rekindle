pub mod request;
pub mod reply;
pub mod notify;
pub mod publish;
pub mod reject;

use crate::v4::codec::{decode_prefix, CodecError};
use crate::v4::wire::frame_kind::DatagramKind;

/// The id its sender knows a datagram of `kind` by: what an acknowledgement
/// or a refusal of it names. `None` for a REJECT, which has no id of its own.
///
/// # Errors
///
/// `Truncated` for a payload shorter than its id.
pub fn message_id(kind: DatagramKind, payload: &[u8]) -> Result<Option<uuid::Uuid>, CodecError> {
    match kind {
        // Each of these layouts leads with its message id.
        DatagramKind::Request | DatagramKind::Reply | DatagramKind::Notify | DatagramKind::Publish => {
            decode_prefix(payload, |r| r.uuid("message_id")).map(Some)
        }
        DatagramKind::Reject => Ok(None),
    }
}

/// The request a datagram of `kind` answers: a REPLY's correlation id, a
/// REJECT's rejected message id. `None` for a kind that answers nothing.
///
/// # Errors
///
/// A `CodecError` for a payload that ends before the id.
pub fn answered(kind: DatagramKind, payload: &[u8]) -> Result<Option<uuid::Uuid>, CodecError> {
    match kind {
        DatagramKind::Reply => decode_prefix(payload, |r| {
            r.uuid("message_id")?;
            r.uuid("correlation_id")
        })
        .map(Some),
        DatagramKind::Reject => decode_prefix(payload, |r| {
            r.failure_code("reason_code")?;
            r.u32("detail_len")?;
            r.uuid("rejected_message_id")
        })
        .map(Some),
        DatagramKind::Request | DatagramKind::Notify | DatagramKind::Publish => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::clearance::Clearance;
    use crate::v4::wire::failure::FailureCode;

    const ID: uuid::Uuid = uuid::Uuid::from_u128(7);
    const ASKED: uuid::Uuid = uuid::Uuid::from_u128(9);

    #[test]
    fn the_ids_agree_with_the_full_decodes() {
        let mut request = Vec::new();
        request::encode(
            &request::DatagramRequestPayload {
                message_id: ID,
                reply_timeout_ms: 1,
                sender_clearance: Clearance::Internal,
                application_payload: b"ask",
                conditions: &[],
            },
            &mut request,
        )
        .unwrap();
        assert_eq!(message_id(DatagramKind::Request, &request), Ok(Some(ID)));
        assert_eq!(answered(DatagramKind::Request, &request), Ok(None));

        let mut reply = Vec::new();
        reply::encode(
            &reply::DatagramReplyPayload {
                message_id: ID,
                correlation_id: ASKED,
                status_phase: 3,
                application_payload: b"answer",
                status_reason: "",
                status_message: "",
                conditions: &[],
            },
            &mut reply,
        )
        .unwrap();
        assert_eq!(message_id(DatagramKind::Reply, &reply), Ok(Some(ID)));
        assert_eq!(answered(DatagramKind::Reply, &reply), Ok(Some(ASKED)));

        let mut reject = Vec::new();
        reject::encode(
            &reject::DatagramRejectPayload {
                reason_code: FailureCode::RouteDenied,
                rejected_message_id: ASKED,
                detail: "no".to_owned(),
            },
            &mut reject,
        )
        .unwrap();
        assert_eq!(message_id(DatagramKind::Reject, &reject), Ok(None));
        assert_eq!(answered(DatagramKind::Reject, &reject), Ok(Some(ASKED)));
    }

    #[test]
    fn a_payload_shorter_than_its_id_is_refused() {
        assert!(matches!(message_id(DatagramKind::Notify, &[0; 15]), Err(CodecError::Truncated { .. })));
        assert!(matches!(answered(DatagramKind::Reply, &[0; 31]), Err(CodecError::Truncated { .. })));
    }
}
