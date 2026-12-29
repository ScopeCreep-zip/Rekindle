//! The duress passphrase (plan E7.1, quick wipe).
//!
//! Arming writes `Argon2id(duress passphrase, duress_salt, the header's
//! params)[..32]` into the header's duress tag under a fresh duress salt;
//! disarming refills both with random bytes, so an armed header and an
//! unarmed one look alike. Every open with a passphrase computes the duress
//! derivation first and the real one second, always both, so it takes the same
//! time armed or not; a match is [`crate::VaultError::Duress`], and the Host
//! wipes the root.

use rand::RngCore;
use subtle::ConstantTimeEq;

use crate::error::VaultError;
use crate::header::{Stretch, VaultHeader};

/// The tag `passphrase` gives under `salt`.
fn tag(passphrase: &str, stretch: Stretch, salt: &[u8; 32]) -> Result<[u8; 32], VaultError> {
    let stretched = stretch.run(passphrase, salt)?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&stretched[..32]);
    Ok(out)
}

/// Whether `passphrase` is the duress passphrase `header` holds, compared
/// in constant time. Runs the full Argon2id whether armed or not.
///
/// # Errors
/// Parameters `argon2` refuses (a corrupt header).
pub(crate) fn matches(passphrase: &str, header: &VaultHeader) -> Result<bool, VaultError> {
    let mut candidate = tag(passphrase, header.stretch, &header.duress_salt)?;
    let equal = candidate.ct_eq(&header.duress_tag).into();
    zeroize::Zeroize::zeroize(&mut candidate);
    Ok(equal)
}

/// What a header holds for the duress passphrase, made before the vault is
/// asked to store it ([`crate::VaultStore::set_duress`]): the derivation is
/// slow, and nobody waits for the vault meanwhile.
pub struct DuressPair(Option<([u8; 32], [u8; 32])>);

impl DuressPair {
    /// `passphrase` armed, under a fresh salt. The caller has checked that it
    /// is not the vault's own.
    ///
    /// # Errors
    /// Parameters `argon2` refuses (a corrupt header).
    pub fn armed(passphrase: &str, stretch: Stretch) -> Result<Self, VaultError> {
        let mut salt = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut salt);
        let tag = tag(passphrase, stretch, &salt)?;
        Ok(Self(Some((salt, tag))))
    }

    /// Nothing armed: random bytes.
    #[must_use]
    pub fn unarmed() -> Self {
        Self(None)
    }

    pub(crate) fn write(&self, header: &mut VaultHeader) {
        match self.0 {
            Some((salt, tag)) => (header.duress_salt, header.duress_tag) = (salt, tag),
            None => header.randomize_duress(),
        }
    }
}

#[cfg(test)]
#[path = "duress_tests.rs"]
mod tests;
