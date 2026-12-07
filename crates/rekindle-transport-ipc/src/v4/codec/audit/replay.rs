//! AUDIT_REPLAY codec: the chain inputs of the packets an AUDIT_GAP named.
//!
//! Layout: link_count (u32) | reserved (4) | link_count × [session_seq
//! (u64) | key_epoch (u8) | reserved (7) | envelope_hash (32) |
//! header_hash (32) | ciphertext_hash (32)].
//!
//! A replay repairs a chain, and a chain is made of its packets' link
//! inputs (`audit::chain::LinkInput`), not of the packets: what is replayed
//! is those. The replay of a whole gap, at the reorder window's
//! `MAX_GAP_SEQS` links, fits one Audit lane frame. A replay names no gap:
//! each link carries its sequence, and its receiver places the ones its
//! chain waits on.

use crate::v4::audit::chain::LinkInput;
use crate::v4::codec::{decode_exact, write_u32_len, CodecError};

/// The bytes of one link input in a replay.
pub const LINK_LEN: usize = 112;

/// An AUDIT_REPLAY; its links borrow from the frame it was decoded from,
/// and are read from it one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuditReplayPayload<'a> {
    /// `link_count` links, `LINK_LEN` bytes each, checked at decode.
    links: &'a [u8],
}

impl<'a> AuditReplayPayload<'a> {
    /// The links replayed, in the order sent.
    pub fn links(&self) -> impl ExactSizeIterator<Item = LinkInput> + 'a {
        self.links.chunks_exact(LINK_LEN).map(|link| {
            let field = |at: usize| -> [u8; 32] { link[at..at + 32].try_into().expect("32 bytes of a link") };
            LinkInput {
                session_seq: u64::from_le_bytes(link[..8].try_into().expect("8 bytes of a link")),
                key_epoch: link[8],
                envelope_hash: field(16),
                header_hash: field(48),
                ciphertext_hash: field(80),
            }
        })
    }
}

/// The bytes before a replay's links: their count and the reserved four.
const HEAD_LEN: usize = 8;

/// Append the REPLAY of `links` to `buf`.
///
/// # Errors
///
/// `TooLong` for more than `u32::MAX` links.
pub fn encode(links: &[LinkInput], buf: &mut Vec<u8>) -> Result<(), CodecError> {
    buf.reserve(HEAD_LEN + links.len() * LINK_LEN);
    write_u32_len(buf, "links", links.len())?;
    buf.extend_from_slice(&[0u8; 4]);
    for link in links {
        buf.extend_from_slice(&link.session_seq.to_le_bytes());
        buf.push(link.key_epoch);
        buf.extend_from_slice(&[0u8; 7]);
        buf.extend_from_slice(&link.envelope_hash);
        buf.extend_from_slice(&link.header_hash);
        buf.extend_from_slice(&link.ciphertext_hash);
    }
    Ok(())
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one REPLAY: fewer
/// links than it declares, a key epoch that is no epoch bit, or reserved
/// bytes set.
pub fn decode(buf: &[u8]) -> Result<AuditReplayPayload<'_>, CodecError> {
    decode_exact(buf, |r| {
        let count = r.u32("link_count")?;
        r.reserved("replay_reserved", 4)?;
        let links = r.sized("links", u64::from(count) * LINK_LEN as u64)?;
        for link in links.chunks_exact(LINK_LEN) {
            if link[8] > 1 {
                return Err(CodecError::Invalid { field: "key_epoch", value: u64::from(link[8]) });
            }
            if link[9..16].iter().any(|byte| *byte != 0) {
                return Err(CodecError::ReservedNonZero { field: "link_reserved" });
            }
        }
        Ok(AuditReplayPayload { links })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::audit::gap::MAX_GAP_SEQS;
    use crate::v4::wire::constants::{AEAD_TAG_LEN, MAX_BODY_LEN_AUDIT};
    use crate::v4::wire::outbound::CLASS_AND_KIND_LEN;

    fn link(session_seq: u64) -> LinkInput {
        LinkInput { session_seq, key_epoch: 1, envelope_hash: [1; 32], header_hash: [2; 32], ciphertext_hash: [3; 32] }
    }

    fn encoded(links: &[LinkInput]) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(links, &mut buf).expect("a replay of a gap encodes");
        buf
    }

    #[test]
    fn a_replay_round_trips_its_links() {
        let links = [link(7), link(9)];
        let bytes = encoded(&links);
        assert_eq!(bytes.len(), HEAD_LEN + 2 * LINK_LEN);
        assert_eq!(decode(&bytes).unwrap().links().collect::<Vec<_>>(), links);
    }

    #[test]
    fn fewer_links_than_declared_or_a_link_that_is_none_is_refused() {
        let mut bytes = encoded(&[link(7)]);
        bytes[0] = 2;
        assert!(matches!(decode(&bytes), Err(CodecError::Truncated { field: "links", .. })));
        let mut bytes = encoded(&[link(7)]);
        bytes[HEAD_LEN + 8] = 2;
        assert_eq!(decode(&bytes), Err(CodecError::Invalid { field: "key_epoch", value: 2 }));
        let mut bytes = encoded(&[link(7)]);
        bytes[HEAD_LEN + 9] = 1;
        assert_eq!(decode(&bytes), Err(CodecError::ReservedNonZero { field: "link_reserved" }));
    }

    #[test]
    fn the_replay_of_the_longest_gap_fits_one_audit_frame() {
        let links: Vec<LinkInput> = (0u64..).take(MAX_GAP_SEQS).map(link).collect();
        let body = u32::try_from(CLASS_AND_KIND_LEN + encoded(&links).len() + AEAD_TAG_LEN).expect("a replay's body fits a u32");
        assert!(body <= MAX_BODY_LEN_AUDIT, "{body} bytes of {MAX_BODY_LEN_AUDIT}");
    }
}
