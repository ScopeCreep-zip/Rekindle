//! An admission of ours to a group DM that we ended, kept only as a keyed
//! digest (#124): a later copy of an invite or key frame for it is judged
//! by equality, and the row names no group to whoever reads the database.
//! The key is derived from our identity secret under its own context
//! (`docs/security/crypto-primitives.md` §7: BLAKE3 for domain-separated
//! identifiers); without it a digest cannot be tested against a group id.

use rekindle_types::domains;

/// The digest of our admission `generation` to `group_id`, keyed by
/// `identity_secret`.
#[must_use]
pub fn digest(identity_secret: &[u8; 32], group_id: &[u8; 16], generation: &[u8; 16]) -> [u8; 32] {
    let key = blake3::derive_key(domains::GROUP_DM_OWN_ENDED_KEY, identity_secret);
    let mut input = [0u8; 32];
    input[..16].copy_from_slice(group_id);
    input[16..].copy_from_slice(generation);
    *blake3::keyed_hash(&key, &input).as_bytes()
}

#[cfg(test)]
#[path = "own_ended_tests.rs"]
mod tests;
