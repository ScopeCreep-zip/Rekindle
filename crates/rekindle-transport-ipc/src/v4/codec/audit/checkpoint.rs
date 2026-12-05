//! AUDIT_CHECKPOINT codec.
//!
//! Layout (88): next_seq (u64) | checkpoint_seq (u64) | wall_clock_ns
//! (u64) | chain_link (32) | anchor_link (32).

use crate::v4::codec::{decode_exact, CodecError};

/// The sender's outbound audit chain at one position: its receiver holds
/// the same link in its inbound chain there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditCheckpointPayload {
    /// The position: every packet of the sender's below this session
    /// sequence is chained.
    pub next_seq: u64,
    /// The checkpoint's number among the sender's.
    pub checkpoint_seq: u64,
    pub wall_clock_ns: u64,
    /// The chain's link at the position.
    pub chain_link: [u8; 32],
    /// The anchor the chain's current key epoch started from.
    pub anchor_link: [u8; 32],
}

/// Append the CHECKPOINT to `buf`.
pub fn encode(p: &AuditCheckpointPayload, buf: &mut Vec<u8>) {
    buf.extend_from_slice(&p.next_seq.to_le_bytes());
    buf.extend_from_slice(&p.checkpoint_seq.to_le_bytes());
    buf.extend_from_slice(&p.wall_clock_ns.to_le_bytes());
    buf.extend_from_slice(&p.chain_link);
    buf.extend_from_slice(&p.anchor_link);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one CHECKPOINT.
pub fn decode(buf: &[u8]) -> Result<AuditCheckpointPayload, CodecError> {
    decode_exact(buf, |r| {
        Ok(AuditCheckpointPayload {
            next_seq: r.u64("next_seq")?,
            checkpoint_seq: r.u64("checkpoint_seq")?,
            wall_clock_ns: r.u64("wall_clock_ns")?,
            chain_link: r.array("chain_link")?,
            anchor_link: r.array("anchor_link")?,
        })
    })
}
