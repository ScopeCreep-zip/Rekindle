//! CHANNEL_GOODBYE codec.
//!
//! Layout (16): reason (u32 failure code: `NoError` for an orderly close) |
//! drain_timeout_ms (u32) | final_session_seq (u64).

use crate::v4::codec::{decode_exact, write_failure_code, CodecError};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoodbyePayload {
    /// Why the sender closes: `NoError` for an orderly close.
    pub reason: FailureCode,
    pub drain_timeout_ms: u32,
    pub final_session_seq: u64,
}

/// Append the GOODBYE to `buf`.
pub fn encode(p: &GoodbyePayload, buf: &mut Vec<u8>) {
    write_failure_code(buf, p.reason);
    buf.extend_from_slice(&p.drain_timeout_ms.to_le_bytes());
    buf.extend_from_slice(&p.final_session_seq.to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one GOODBYE.
pub fn decode(buf: &[u8]) -> Result<GoodbyePayload, CodecError> {
    decode_exact(buf, |r| {
        Ok(GoodbyePayload {
            reason: r.failure_code("reason")?,
            drain_timeout_ms: r.u32("drain_timeout_ms")?,
            final_session_seq: r.u64("final_session_seq")?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_round_trips_whether_or_not_this_end_names_it() {
        // Orderly, one of the protocol's, an application's, a later
        // version's.
        for reason in [FailureCode::NoError, FailureCode::ServerShutdown, FailureCode::Application(3), FailureCode::from(0xFFFF_FFFF)] {
            let payload = GoodbyePayload { reason, drain_timeout_ms: 7, final_session_seq: 9 };
            let mut buf = Vec::new();
            encode(&payload, &mut buf);
            assert_eq!(decode(&buf), Ok(payload));
        }
        assert_eq!(FailureCode::from(0xFFFF_FFFF), FailureCode::Unknown(0xFFFF_FFFF));
    }
}
