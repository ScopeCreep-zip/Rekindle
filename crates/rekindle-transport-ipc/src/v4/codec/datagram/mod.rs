pub mod request;
pub mod reply;
pub mod notify;
pub mod publish;
pub mod reject;

use crate::v4::codec::{CodecError, Reader};
use crate::v4::wire::frame_kind::DatagramKind;

/// Where the payload of a request, a notification or a reply is.
///
/// A payload that fits its Control frame rides in it. A larger one (up to
/// `wire::constants::MAX_MESSAGE_LEN`) is sent first, as a transfer on a
/// body stream, and the datagram carries that transfer's id in place of
/// the bytes: the content is with the receiver, whole and proved, before
/// the frame that names it is sent. One byte of the datagram's head says
/// which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Body<'a> {
    /// In the frame: the bytes run to the frame's end.
    Inline(&'a [u8]),
    /// In the transfer of this id, which its receiver already holds.
    Transfer(uuid::Uuid),
}

impl<'a> Body<'a> {
    const INLINE: u8 = 0;
    const TRANSFER: u8 = 1;

    /// The byte of the head that says where the body is.
    pub(super) fn carrier(&self) -> u8 {
        match self {
            Self::Inline(_) => Self::INLINE,
            Self::Transfer(_) => Self::TRANSFER,
        }
    }

    /// The bytes the body adds to the frame after its head.
    pub(super) fn len(&self) -> usize {
        match self {
            Self::Inline(bytes) => bytes.len(),
            Self::Transfer(id) => id.as_bytes().len(),
        }
    }

    /// Append what follows the head.
    pub(super) fn write(&self, buf: &mut Vec<u8>) {
        match self {
            Self::Inline(bytes) => buf.extend_from_slice(bytes),
            Self::Transfer(id) => buf.extend_from_slice(id.as_bytes()),
        }
    }

    /// The body of a frame whose head stated `carrier`: everything `r` has
    /// left.
    ///
    /// # Errors
    ///
    /// `Invalid` for a carrier byte that names none; `Truncated` for a
    /// transfer's id cut short. Bytes after a transfer's id are refused
    /// by `decode_exact`.
    pub(super) fn read(carrier: u8, r: &mut Reader<'a>) -> Result<Self, CodecError> {
        match carrier {
            Self::INLINE => Ok(Self::Inline(r.rest())),
            Self::TRANSFER => r.uuid("body_transfer").map(Self::Transfer),
            other => Err(CodecError::Invalid { field: "body_carrier", value: u64::from(other) }),
        }
    }

    /// The transfer the body is in, when it is in one.
    #[must_use]
    pub fn transfer(&self) -> Option<uuid::Uuid> {
        match self {
            Self::Inline(_) => None,
            Self::Transfer(id) => Some(*id),
        }
    }
}

impl<'a> From<&'a [u8]> for Body<'a> {
    fn from(bytes: &'a [u8]) -> Self {
        Self::Inline(bytes)
    }
}

impl<'a, const N: usize> From<&'a [u8; N]> for Body<'a> {
    fn from(bytes: &'a [u8; N]) -> Self {
        Self::Inline(bytes)
    }
}

impl<'a> From<&'a Vec<u8>> for Body<'a> {
    fn from(bytes: &'a Vec<u8>) -> Self {
        Self::Inline(bytes)
    }
}

/// The transfer that holds the body of the datagram `payload` of `kind`,
/// when its body is in one: read through the kind's own codec. `None` for
/// a body in its frame, a kind that has none elsewhere, or a payload that
/// does not decode.
#[must_use]
pub fn body_transfer(kind: DatagramKind, payload: &[u8]) -> Option<uuid::Uuid> {
    match kind {
        DatagramKind::Request => request::decode(payload).ok()?.body.transfer(),
        DatagramKind::Notify => notify::decode(payload).ok()?.body.transfer(),
        DatagramKind::Reply => reply::decode(payload).ok()?.body.transfer(),
        DatagramKind::Publish | DatagramKind::Reject => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::clearance::Clearance;

    fn encoded(write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut buf = Vec::new();
        write(&mut buf);
        buf
    }

    /// A request, a notification and a reply, each naming `body`.
    fn each(body: Body<'_>) -> [(DatagramKind, Vec<u8>); 3] {
        let id = uuid::Uuid::from_u128(7);
        let asked = request::DatagramRequestPayload { message_id: id, reply_timeout_ms: 250, sender_clearance: Clearance::Internal, body };
        let told = notify::DatagramNotifyPayload { message_id: id, sender_clearance: Clearance::Internal, body };
        let answered = reply::DatagramReplyPayload { message_id: id, delivery: 9, status_phase: 3, body };
        [
            (DatagramKind::Request, encoded(|buf| request::encode(&asked, buf))),
            (DatagramKind::Notify, encoded(|buf| notify::encode(&told, buf))),
            (DatagramKind::Reply, encoded(|buf| reply::encode(&answered, buf))),
        ]
    }

    #[test]
    fn a_body_in_a_transfer_is_named_by_its_id_and_one_in_its_frame_names_none() {
        let named = uuid::Uuid::from_u128(0xB0D7);
        for (kind, frame) in each(Body::Transfer(named)) {
            assert_eq!(body_transfer(kind, &frame), Some(named), "{kind:?}");
        }
        for (kind, frame) in each(Body::Inline(b"within the frame")) {
            assert_eq!(body_transfer(kind, &frame), None, "{kind:?}");
        }
    }

    #[test]
    fn a_transfers_id_is_all_that_follows_the_head_and_an_unknown_carrier_names_nothing() {
        let named = uuid::Uuid::from_u128(0xB0D7);
        for (kind, mut frame) in each(Body::Transfer(named)) {
            // The id cut short.
            assert_eq!(body_transfer(kind, &frame[..frame.len() - 1]), None, "{kind:?}: an id cut short");
            // A byte after the id.
            frame.push(0);
            assert_eq!(body_transfer(kind, &frame), None, "{kind:?}: bytes after the id");
        }
        // A carrier byte that names none: the head's is the byte after
        // the clearance (REQUEST, NOTIFY) or after the status (REPLY).
        let carrier_at = |kind| match kind {
            DatagramKind::Request => 21,
            DatagramKind::Notify => 17,
            _ => 28,
        };
        for (kind, mut frame) in each(Body::Inline(b"x")) {
            frame[carrier_at(kind)] = 2;
            let refused = match kind {
                DatagramKind::Request => request::decode(&frame).err(),
                DatagramKind::Notify => notify::decode(&frame).err(),
                _ => reply::decode(&frame).err(),
            };
            assert_eq!(refused, Some(CodecError::Invalid { field: "body_carrier", value: 2 }), "{kind:?}");
        }
    }
}
