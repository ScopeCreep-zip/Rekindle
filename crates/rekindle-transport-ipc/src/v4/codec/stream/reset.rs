//! STREAM_RESET codec: the sender ends the transfer it names for good,
//! with its reason. Nothing of the transfer is kept for a resume.
//!
//! Layout (24): transfer_id (16) | reason_code (u32) | reserved (4).

use crate::v4::codec::{decode_exact, write_failure_code, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamResetPayload {
    pub transfer_id: uuid::Uuid,
    pub reason_code: FailureCode,
}

/// Append the STREAM_RESET to `buf`.
pub fn encode(p: &StreamResetPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(p.transfer_id.as_bytes());
    write_failure_code(buf, p.reason_code);
    buf.extend_from_slice(&[0u8; 4]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_RESET.
pub fn decode(buf: &[u8]) -> Result<StreamResetPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let reason_code = r.failure_code("reason_code")?;
        r.reserved("reset_reserved", 4)?;
        Ok(StreamResetPayload { transfer_id, reason_code })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_round_trips_and_its_reserved_bytes_are_zero() {
        let reset = StreamResetPayload { transfer_id: uuid::Uuid::from_u128(2), reason_code: FailureCode::Application(7) };
        let mut bytes = Vec::new();
        encode(&reset, &mut bytes);
        assert_eq!(bytes.len(), 24);
        assert_eq!(decode(&bytes), Ok(reset));
        bytes[23] = 1;
        assert!(matches!(decode(&bytes), Err(CodecError::ReservedNonZero { .. })));
    }
}
