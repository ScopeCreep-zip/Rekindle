//! STREAM_OPEN codec.
//!
//! Layout (64): transfer_id (16) | total_bytes (u64) | chunk_size (u32) |
//! clearance_required (u8) | reserved (3) | content_hash (32).
//!
//! The chunk count is not on the wire: it follows from the bytes and the
//! chunk size (`stream::inbound::chunk_count`), and a number stated beside
//! them could only disagree.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::stream::inbound::Announced;
use crate::v4::wire::clearance::Clearance;

/// A STREAM_OPEN: what its sender announces of the transfer, once, before
/// any chunk of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamOpenPayload {
    pub transfer_id: uuid::Uuid,
    /// The transfer's bytes, chunk size and content hash.
    pub announced: Announced,
    pub clearance_required: Clearance,
}

/// A STREAM_OPEN's bytes.
const LEN: usize = 64;

/// Append the STREAM_OPEN to `buf`.
pub fn encode(p: &StreamOpenPayload, buf: &mut Vec<u8>) {
    buf.reserve(LEN);
    buf.extend_from_slice(p.transfer_id.as_bytes());
    buf.extend_from_slice(&p.announced.total_bytes().to_le_bytes());
    buf.extend_from_slice(&p.announced.chunk_size().to_le_bytes());
    buf.push(p.clearance_required as u8);
    buf.extend_from_slice(&[0; 3]);
    buf.extend_from_slice(p.announced.content_hash());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_OPEN;
/// `Invalid` for one announcing bytes its chunk size cannot divide into
/// chunks (none of a size, or more than a chunk index names).
pub fn decode(buf: &[u8]) -> Result<StreamOpenPayload, CodecError> {
    decode_exact(buf, |r| {
        let transfer_id = r.uuid("transfer_id")?;
        let total_bytes = r.u64("total_bytes")?;
        let chunk_size = r.u32("chunk_size")?;
        let clearance_required = r.clearance("clearance_required")?;
        r.reserved("open_reserved", 3)?;
        let content_hash = r.array("content_hash")?;
        let announced = Announced::new(total_bytes, chunk_size, content_hash)
            .ok_or(CodecError::Invalid { field: "total_bytes", value: total_bytes })?;
        Ok(StreamOpenPayload { transfer_id, announced, clearance_required })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(total_bytes: u64, chunk_size: u32) -> StreamOpenPayload {
        StreamOpenPayload {
            transfer_id: uuid::Uuid::from_u128(7),
            announced: Announced::new(total_bytes, chunk_size, [3; 32]).expect("a transfer its chunk size divides"),
            clearance_required: Clearance::Internal,
        }
    }

    fn encoded(open: &StreamOpenPayload) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(open, &mut buf);
        buf
    }

    #[test]
    fn an_open_round_trips_and_its_chunk_count_follows_from_its_size() {
        for (total_bytes, chunk_size, chunks) in [(0, 16, 0), (16, 16, 1), (33, 16, 3), (u64::from(u32::MAX), 1, u32::MAX)] {
            let stated = open(total_bytes, chunk_size);
            let bytes = encoded(&stated);
            assert_eq!(bytes.len(), LEN);
            let decoded = decode(&bytes).expect("it decodes");
            assert_eq!(decoded, stated);
            assert_eq!(decoded.announced.chunks(), chunks);
        }
    }

    #[test]
    fn an_open_announcing_bytes_its_chunk_size_cannot_divide_is_refused() {
        // Bytes with no chunk size; more chunks than an index names.
        for (total_bytes, chunk_size) in [(1u64, 0u32), (u64::from(u32::MAX) + 1, 1)] {
            let mut bytes = encoded(&open(16, 16));
            bytes[16..24].copy_from_slice(&total_bytes.to_le_bytes());
            bytes[24..28].copy_from_slice(&chunk_size.to_le_bytes());
            assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "total_bytes", value: total_bytes }));
        }
    }

    #[test]
    fn reserved_bytes_must_be_zero_and_nothing_follows_the_hash() {
        let mut bytes = encoded(&open(16, 16));
        bytes.push(0);
        assert_eq!(decode(&bytes), Err(CodecError::Trailing { remaining: 1 }));
        bytes.pop();
        // transfer_id 16, total 8, chunk_size 4, clearance 1.
        bytes[29] = 1;
        assert!(matches!(decode(&bytes), Err(CodecError::ReservedNonZero { .. })));
    }
}
