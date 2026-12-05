//! STREAM_FIN codec.
//!
//! Layout (80): total_bytes (u64) | fault_count (u32) | reserved (4) |
//! final_content_hash (32) | final_audit_link (32).

use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamFinPayload {
    pub total_bytes: u64,
    pub fault_count: u32,
    pub final_content_hash: [u8; 32],
    pub final_audit_link: [u8; 32],
}

/// Append the STREAM_FIN to `buf`.
pub fn encode(p: &StreamFinPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.total_bytes.to_le_bytes());
    buf.extend_from_slice(&p.fault_count.to_le_bytes());
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&p.final_content_hash);
    buf.extend_from_slice(&p.final_audit_link);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one STREAM_FIN.
pub fn decode(buf: &[u8]) -> Result<StreamFinPayload, CodecError> {
    decode_exact(buf, |r| {
        let total_bytes = r.u64("total_bytes")?;
        let fault_count = r.u32("fault_count")?;
        r.reserved("fin_reserved", 4)?;
        Ok(StreamFinPayload {
            total_bytes,
            fault_count,
            final_content_hash: r.array("final_content_hash")?,
            final_audit_link: r.array("final_audit_link")?,
        })
    })
}
