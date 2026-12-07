//! STREAM_NACK codec.
//!
//! Layout: reason_code (u32) | rejected_chunk_idx (u32) | detail_len (u32)
//! | reserved (4) | transfer_id (16; nil for none) | detail (UTF-8).
//!
//! A refusal names the transfer it refuses, as STREAM_ACK and
//! STREAM_CREDIT name theirs: stream numbers are reused, so a refusal that
//! named only its stream would be taken for the stream's next transfer
//! when it arrives after its own has ended. It names none only when the
//! frame refused named none (a chunk of a stream with no transfer open).
//!
//! The detail borrows (see `channel::error`).

use crate::v4::codec::{decode_exact, write_detail_len, write_failure_code, CodecError, Detail};
use crate::v4::wire::failure::FailureCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamNackPayload<'a> {
    pub reason_code: FailureCode,
    /// The transfer refused.
    pub transfer_id: Option<uuid::Uuid>,
    pub rejected_chunk_idx: u32,
    pub detail: Detail<'a>,
}

/// Append the STREAM_NACK to `buf`.
pub fn encode(p: &StreamNackPayload<'_>, buf: &mut Vec<u8>) {
    let detail = p.detail.as_str().as_bytes();
    buf.reserve(32 + detail.len());
    write_failure_code(buf, p.reason_code);
    buf.extend_from_slice(&p.rejected_chunk_idx.to_le_bytes());
    write_detail_len(buf, p.detail);
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(p.transfer_id.unwrap_or_else(uuid::Uuid::nil).as_bytes());
    buf.extend_from_slice(detail);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_NACK.
pub fn decode(buf: &[u8]) -> Result<StreamNackPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let reason_code = r.failure_code("reason_code")?;
        let rejected_chunk_idx = r.u32("rejected_chunk_idx")?;
        let detail_len = r.u32("detail_len")?;
        r.reserved("stream_nack_reserved", 4)?;
        let transfer_id = Some(r.uuid("transfer_id")?).filter(|id| !id.is_nil());
        let detail = r.detail("detail", detail_len)?;
        Ok(StreamNackPayload { reason_code, transfer_id, rejected_chunk_idx, detail })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_round_trips_naming_its_transfer_or_none() {
        for transfer_id in [Some(uuid::Uuid::from_u128(11)), None] {
            let refusal = StreamNackPayload {
                reason_code: FailureCode::FrameMalformed,
                transfer_id,
                rejected_chunk_idx: 3,
                detail: Detail::of("why"),
            };
            let mut bytes = Vec::new();
            encode(&refusal, &mut bytes);
            assert_eq!((bytes.len(), decode(&bytes)), (32 + 3, Ok(refusal)));
        }
    }
}
