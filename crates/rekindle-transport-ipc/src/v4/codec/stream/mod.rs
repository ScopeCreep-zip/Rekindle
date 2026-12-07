pub mod open;
pub mod ack;
pub mod nack;
pub mod resume;
pub mod resume_deny;
pub mod reference;
pub mod credit;
pub mod cancel;
pub mod held;
pub mod reset;

use crate::v4::wire::frame_kind::StreamKind;

/// The transfer a stream frame of `kind` names, read from the head of its
/// `payload` without decoding the rest: for a refusal of the frame to name
/// it, whatever else of the frame did not decode. `None` for a kind whose
/// payload does not lead with a transfer id (a chunk, a refusal), and for
/// a payload too short to hold one.
#[must_use]
pub fn transfer_id(kind: StreamKind, payload: &[u8]) -> Option<uuid::Uuid> {
    match kind {
        StreamKind::Open
        | StreamKind::Resume
        | StreamKind::ResumeDeny
        | StreamKind::Reference
        | StreamKind::Cancel
        | StreamKind::Held
        | StreamKind::Reset
        | StreamKind::Ack
        | StreamKind::Credit => payload.first_chunk::<16>().map(|id| uuid::Uuid::from_bytes(*id)),
        StreamKind::Payload | StreamKind::Nack => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::stream::inbound::Announced;
    use crate::v4::stream::resume::Held;
    use crate::v4::wire::clearance::Clearance;
    use crate::v4::wire::failure::FailureCode;

    /// The id read from the head is the id each codec decodes.
    #[test]
    fn the_transfer_a_frame_names_is_read_from_its_head() {
        let id = uuid::Uuid::from_u128(0x0102_0304_0506_0708_090A_0B0C_0D0E_0F10);
        let announced = Announced::new(16, 16, [1; 32]).expect("one chunk");

        let mut opened = Vec::new();
        open::encode(&open::StreamOpenPayload { transfer_id: id, announced, clearance_required: Clearance::Internal }, &mut opened);
        assert_eq!(transfer_id(StreamKind::Open, &opened), Some(id));
        assert_eq!(open::decode(&opened).map(|open| open.transfer_id), Ok(id));

        let mut offered = Vec::new();
        reference::encode(
            &reference::StreamReferencePayload { transfer_id: id, content_hash: [2; 32], total_bytes: 9, sender_clearance: Clearance::Internal },
            &mut offered,
        );
        assert_eq!(transfer_id(StreamKind::Reference, &offered), Some(id));

        let mut cancelled = Vec::new();
        cancel::encode(&cancel::StreamCancelPayload { transfer_id: id }, &mut cancelled);
        assert_eq!(transfer_id(StreamKind::Cancel, &cancelled), Some(id));

        let mut stated = Vec::new();
        held::encode(&held::StreamHeldPayload { transfer_id: id, held: Held { chunks: 1, bytes: 16, kept_for_ms: 5 } }, &mut stated);
        assert_eq!(transfer_id(StreamKind::Held, &stated), Some(id));

        let mut resumed = Vec::new();
        resume::encode(&resume::StreamResumePayload { transfer_id: id, announced }, &mut resumed);
        assert_eq!(transfer_id(StreamKind::Resume, &resumed), Some(id));

        let mut denied = Vec::new();
        resume_deny::encode(
            &resume_deny::StreamResumeDenyPayload { transfer_id: id, reason_code: FailureCode::ResumeWindowExpired },
            &mut denied,
        );
        assert_eq!(transfer_id(StreamKind::ResumeDeny, &denied), Some(id));

        let mut ended = Vec::new();
        reset::encode(&reset::StreamResetPayload { transfer_id: id, reason_code: FailureCode::NoError }, &mut ended);
        assert_eq!(transfer_id(StreamKind::Reset, &ended), Some(id));

        assert_eq!(transfer_id(StreamKind::Open, &opened[..15]), None, "too short to name one");
        assert_eq!(transfer_id(StreamKind::Payload, &opened), None, "a chunk names none");
    }
}
