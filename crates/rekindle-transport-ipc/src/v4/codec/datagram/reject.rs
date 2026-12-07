//! DATAGRAM_REJECT codec.
//!
//! Layout: reason_code (u32) | detail_len (u32) | delivery (u64) |
//! detail (UTF-8).
//!
//! The detail borrows (see `channel::error`). The request refused is
//! named by its delivery number, as a reply names the request it answers
//! (`reply`).

use crate::v4::codec::{decode_exact, write_detail_len, write_failure_code, CodecError, Detail};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatagramRejectPayload<'a> {
    pub reason_code: FailureCode,
    /// The delivery number of the request refused.
    pub delivery: u64,
    pub detail: Detail<'a>,
}

/// The bytes before the detail.
const HEAD_LEN: usize = 16;

/// Append the REJECT to `buf`.
pub fn encode(p: &DatagramRejectPayload<'_>, buf: &mut Vec<u8>) {
    let detail = p.detail.as_str().as_bytes();
    buf.reserve(HEAD_LEN + detail.len());
    write_failure_code(buf, p.reason_code);
    write_detail_len(buf, p.detail);
    buf.extend_from_slice(&p.delivery.to_le_bytes());
    buf.extend_from_slice(detail);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REJECT.
pub fn decode(buf: &[u8]) -> Result<DatagramRejectPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        let detail_len = r.u32("detail_len")?;
        let delivery = r.u64("delivery")?;
        let detail = r.detail("detail", detail_len)?;
        Ok(DatagramRejectPayload { reason_code, delivery, detail })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reject_round_trips_and_is_read_exactly() {
        let reject = DatagramRejectPayload { reason_code: FailureCode::Application(4), delivery: 9, detail: Detail::of("no") };
        let mut bytes = Vec::new();
        encode(&reject, &mut bytes);
        assert_eq!(bytes.len(), HEAD_LEN + 2);
        assert_eq!(decode(&bytes), Ok(reject));
        assert!(matches!(decode(&bytes[..HEAD_LEN - 1]), Err(CodecError::Truncated { .. })));
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(CodecError::Trailing { remaining: 1 }));
    }
}
