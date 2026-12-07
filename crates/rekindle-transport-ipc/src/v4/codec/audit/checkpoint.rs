//! AUDIT_CHECKPOINT codec: the sender's statement of its outbound chain
//! (`audit::chain::Statement`), and nothing else. Its receiver holds the
//! same link in its inbound chain at that position, and compares.
//!
//! Layout (40): next_seq (u64) | chain_link (32).
//!
//! The link at a position commits to everything the chain was anchored on
//! and chained before it, across every key rotation, so a checkpoint
//! restates none of it.

use crate::v4::audit::chain::Statement;
use crate::v4::codec::{decode_exact, CodecError};

/// Append the CHECKPOINT stating `stated` to `buf`.
pub fn encode(stated: Statement, buf: &mut Vec<u8>) {
    stated.write(buf);
}

/// # Errors
///
/// A `CodecError` for a payload that is not exactly one CHECKPOINT.
pub fn decode(buf: &[u8]) -> Result<Statement, CodecError> {
    decode_exact(buf, Statement::read)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checkpoint_is_exactly_a_statement_of_the_chain() {
        let stated = Statement { next_seq: 12, link: [3; 32] };
        let mut bytes = Vec::new();
        encode(stated, &mut bytes);
        assert_eq!((bytes.len(), decode(&bytes)), (Statement::LEN, Ok(stated)));
        bytes.push(0);
        assert!(matches!(decode(&bytes), Err(CodecError::Trailing { remaining: 1 })));
    }
}
