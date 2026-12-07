//! CHANNEL_REVOKE codec.
//!
//! Layout (32): the address of the content withdrawn. The frame withdraws
//! content and nothing else: a subscription is ended by CHANNEL_UNSUBSCRIBE,
//! a transfer by STREAM_RESET, each answered on its own terms.

use crate::v4::codec::{decode_exact, CodecError, HASH_LEN};

pub const WIRE_SIZE: usize = HASH_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevokePayload {
    /// The content's address, as the two applications name it.
    pub content_hash: [u8; HASH_LEN],
}

/// Append the REVOKE to `buf`.
pub fn encode(payload: &RevokePayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&payload.content_hash);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REVOKE.
pub fn decode(data: &[u8]) -> Result<RevokePayload, CodecError> {
    decode_exact(data, |r| Ok(RevokePayload { content_hash: r.array("content_hash")? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_revoke_is_its_content_address_and_nothing_else() {
        let revoked = RevokePayload { content_hash: [0xC4; HASH_LEN] };
        let mut buf = Vec::new();
        encode(&revoked, &mut buf);
        assert_eq!((buf.len(), decode(&buf)), (WIRE_SIZE, Ok(revoked)));
        assert_eq!(
            decode(&buf[..WIRE_SIZE - 1]),
            Err(CodecError::Truncated { field: "content_hash", needed: HASH_LEN, remaining: HASH_LEN - 1 })
        );
        buf.push(0);
        assert_eq!(decode(&buf), Err(CodecError::Trailing { remaining: 1 }));
    }
}
