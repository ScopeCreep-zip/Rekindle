//! AUDIT_GAP codec: the sender's inbound chain waits on a run of
//! sequences, and states itself below them.
//!
//! Layout (48): next_seq (u64) | chain_link (32) | gap_end_seq (u64).
//!
//! `next_seq` and `chain_link` are the sender's statement of its inbound
//! chain (`audit::chain::Statement`): every sequence below `next_seq` is
//! chained, to that link. The gap is `next_seq..=gap_end_seq`, so where it
//! starts is stated once. Its receiver, whose outbound chain that is,
//! compares the statement as it does every other before it answers.

use crate::v4::audit::chain::Statement;
use crate::v4::audit::gap::Gap;
use crate::v4::codec::{decode_exact, CodecError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditGapPayload {
    /// The sender's inbound chain's link below the gap.
    pub link: [u8; 32],
    /// The sequences it waits on.
    pub gap: Gap,
}

impl AuditGapPayload {
    /// What the sender states of its inbound chain: chained to `link`
    /// below the gap's first sequence.
    #[must_use]
    pub fn stated(&self) -> Statement {
        Statement { next_seq: self.gap.start(), link: self.link }
    }
}

/// Append the GAP to `buf`.
pub fn encode(p: &AuditGapPayload, buf: &mut Vec<u8>) {
    buf.reserve(Statement::LEN + 8);
    p.stated().write(buf);
    buf.extend_from_slice(&p.gap.end().to_le_bytes());
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one GAP, or whose
/// range is no gap (`audit::gap::Gap::new`).
pub fn decode(buf: &[u8]) -> Result<AuditGapPayload, CodecError> {
    decode_exact(buf, |r| {
        let stated = Statement::read(r)?;
        let end = r.u64("gap_end_seq")?;
        let gap = Gap::new(stated.next_seq, end).map_err(|_| CodecError::Invalid { field: "gap_end_seq", value: end })?;
        Ok(AuditGapPayload { link: stated.link, gap })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::gap::MAX_GAP_SEQS;

    #[test]
    fn a_gap_round_trips_with_what_it_states_of_the_chain_below_it() {
        let gap = AuditGapPayload { link: [4; 32], gap: Gap::new(10, 17).unwrap() };
        let mut bytes = Vec::new();
        encode(&gap, &mut bytes);
        assert_eq!((bytes.len(), decode(&bytes)), (48, Ok(gap)));
        assert_eq!(gap.stated(), Statement { next_seq: 10, link: [4; 32] });
    }

    #[test]
    fn a_range_that_is_no_gap_is_refused() {
        let encoded = |start: u64, end: u64| {
            let mut bytes = Vec::new();
            Statement { next_seq: start, link: [0; 32] }.write(&mut bytes);
            bytes.extend_from_slice(&end.to_le_bytes());
            bytes
        };
        assert_eq!(decode(&encoded(5, 4)), Err(CodecError::Invalid { field: "gap_end_seq", value: 4 }), "reversed");
        let beyond = u64::try_from(MAX_GAP_SEQS).unwrap();
        assert_eq!(decode(&encoded(0, beyond)), Err(CodecError::Invalid { field: "gap_end_seq", value: beyond }), "beyond the window");
    }
}
