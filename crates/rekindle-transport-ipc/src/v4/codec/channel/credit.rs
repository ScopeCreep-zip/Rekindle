//! CHANNEL_CREDIT codec: a session's receiver grants its sender a higher
//! limit, and states the window every transfer starts with
//! (`stream::flow_control`).
//!
//! Layout (16): session_chunk_limit (u64) | stream_window_chunks (u32) |
//! reserved (4).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreditPayload {
    /// How many chunks, of every transfer together, the sender may send
    /// in the session.
    pub session_chunk_limit: u64,
    /// How many chunks of a transfer its sender may send before the
    /// transfer's first STREAM_CREDIT.
    pub stream_window_chunks: u32,
}

/// Append the CREDIT to `buf`.
pub fn encode(p: &CreditPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.session_chunk_limit.to_le_bytes());
    buf.extend_from_slice(&p.stream_window_chunks.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one CREDIT.
pub fn decode(buf: &[u8]) -> Result<CreditPayload, CodecError> {
    decode_exact(buf, |r| {
        let session_chunk_limit = r.u64("session_chunk_limit")?;
        let stream_window_chunks = r.u32("stream_window_chunks")?;
        r.reserved("credit_reserved", 4)?;
        Ok(CreditPayload { session_chunk_limit, stream_window_chunks })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grant_round_trips_and_its_reserved_bytes_are_zero() {
        let credit = CreditPayload { session_chunk_limit: 1 << 40, stream_window_chunks: 9 };
        let mut buf = Vec::new();
        encode(&credit, &mut buf);
        assert_eq!(buf.len(), 16);
        assert_eq!(decode(&buf), Ok(credit));
        buf[15] = 1;
        assert!(decode(&buf).is_err());
    }
}
