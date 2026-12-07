//! CHANNEL_ACK codec.
//!
//! Layout: through (u64).
//!
//! `through` is a delivery's number (`handlers::channel::deliveries`): the
//! frame acknowledges every delivery through it that was not refused. It
//! is never zero: deliveries are numbered from one.

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckPayload {
    pub through: u64,
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one ACK, or one that
/// acknowledges through no delivery.
pub fn decode(data: &[u8]) -> Result<AckPayload, CodecError> {
    decode_exact(data, |r| match r.u64("through")? {
        0 => Err(CodecError::Invalid { field: "through", value: 0 }),
        through => Ok(AckPayload { through }),
    })
}

/// Append the ACK to `buf`.
pub fn encode(p: AckPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.through.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ack_round_trips_and_one_through_no_delivery_is_refused() {
        let mut bytes = Vec::new();
        encode(AckPayload { through: 9 }, &mut bytes);
        assert_eq!(decode(&bytes), Ok(AckPayload { through: 9 }));

        assert_eq!(decode(&[0; 8]), Err(CodecError::Invalid { field: "through", value: 0 }));
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(CodecError::Trailing { remaining: 1 }));
    }
}
