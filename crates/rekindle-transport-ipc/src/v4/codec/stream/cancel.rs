//! STREAM_CANCEL codec: the sender stops sending the transfer it names.
//! It states nothing of how far the transfer got: what is held of it is
//! the receiver's to say (STREAM_HELD, `codec::stream::held`).
//!
//! Layout (16): transfer_id (16).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamCancelPayload {
    pub transfer_id: uuid::Uuid,
}

/// Append the STREAM_CANCEL to `buf`.
pub fn encode(p: &StreamCancelPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_CANCEL.
pub fn decode(buf: &[u8]) -> Result<StreamCancelPayload, CodecError> {
    decode_exact(buf, |r| Ok(StreamCancelPayload { transfer_id: r.uuid("transfer_id")? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_round_trips_and_is_exactly_its_transfers_name() {
        let cancel = StreamCancelPayload { transfer_id: uuid::Uuid::from_u128(9) };
        let mut bytes = Vec::new();
        encode(&cancel, &mut bytes);
        assert_eq!(bytes.len(), 16);
        assert_eq!(decode(&bytes), Ok(cancel));
        bytes.push(0);
        assert!(decode(&bytes).is_err(), "a byte beyond the name");
    }
}
