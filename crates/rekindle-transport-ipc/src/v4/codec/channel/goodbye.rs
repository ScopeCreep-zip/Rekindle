//! CHANNEL_GOODBYE codec.
//!
//! Layout (16): reason (u32: zero for an orderly close, else a failure
//! code) | drain_timeout_ms (u32) | final_session_seq (u64).

use crate::v4::codec::{decode_exact, write_reason, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoodbyePayload {
    /// Why the sender closes: `None` for an orderly close.
    pub reason: Option<FailureCode>,
    pub drain_timeout_ms: u32,
    pub final_session_seq: u64,
}

/// Append the GOODBYE to `buf`.
pub fn encode(p: &GoodbyePayload, buf: &mut Vec<u8>) {
    write_reason(buf, p.reason);
    buf.extend_from_slice(&p.drain_timeout_ms.to_le_bytes());
    buf.extend_from_slice(&p.final_session_seq.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one GOODBYE, or whose
/// reason is no failure code.
pub fn decode(buf: &[u8]) -> Result<GoodbyePayload, CodecError> {
    decode_exact(buf, |r| {
        Ok(GoodbyePayload {
            reason: r.reason("reason")?,
            drain_timeout_ms: r.u32("drain_timeout_ms")?,
            final_session_seq: r.u64("final_session_seq")?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(payload: &GoodbyePayload) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(payload, &mut buf);
        buf
    }

    #[test]
    fn a_reason_round_trips_and_an_unknown_one_is_refused() {
        for reason in [None, Some(FailureCode::ServerShutdown)] {
            let payload = GoodbyePayload { reason, drain_timeout_ms: 7, final_session_seq: 9 };
            assert_eq!(decode(&encoded(&payload)), Ok(payload));
        }
        let mut unknown = encoded(&GoodbyePayload { reason: None, drain_timeout_ms: 0, final_session_seq: 0 });
        unknown[..4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        assert_eq!(decode(&unknown), Err(CodecError::Invalid { field: "reason", value: 0xFFFF_FFFF }));
    }
}
