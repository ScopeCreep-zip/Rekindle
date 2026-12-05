//! AUDIT_PROOF codec.
//!
//! Layout: query_id (16) | result_session_seq (u64) | segment_len (u32) |
//! reserved (4) | link (32) | anchor_link (32) | segment_len × link (32).

use crate::v4::codec::{decode_exact, write_u32_len, CodecError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditProofPayload {
    pub query_id: uuid::Uuid,
    pub result_session_seq: u64,
    pub link: [u8; 32],
    pub anchor_link: [u8; 32],
    pub segment: Vec<[u8; 32]>,
}

/// Append the PROOF to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` segment links.
pub fn encode(p: &AuditProofPayload, buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(96 + p.segment.len() * 32);
    buf.extend_from_slice(p.query_id.as_bytes());
    buf.extend_from_slice(&p.result_session_seq.to_le_bytes());
    write_u32_len(buf, "segment", p.segment.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    buf.extend_from_slice(&p.link);
    buf.extend_from_slice(&p.anchor_link);
    for link in &p.segment {
        buf.extend_from_slice(link);
    }
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one PROOF.
pub fn decode(buf: &[u8]) -> Result<AuditProofPayload, CodecError> {
    decode_exact(buf, |r| {
        let query_id = r.uuid("query_id")?;
        let result_session_seq = r.u64("result_session_seq")?;
        let segment_len = r.u32("segment_len")?;
        r.reserved("proof_reserved", 4)?;
        let link = r.array("link")?;
        let anchor_link = r.array("anchor_link")?;
        let segment = r.repeated("segment", u64::from(segment_len), 32, |r| r.array("segment_link"))?;
        Ok(AuditProofPayload { query_id, result_session_seq, link, anchor_link, segment })
    })
}
