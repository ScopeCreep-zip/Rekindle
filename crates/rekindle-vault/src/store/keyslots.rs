//! A vault's factors and keyslots, and changing them while it is open.
//!
//! The header on disk says what opens the vault; the vault itself remembers
//! the generation of the header it last saw. A header older than that was put
//! back from outside, for instance to bring back a key that was taken away,
//! and is refused.

use rekindle_secrets::locked::LockedBox;
use rekindle_types::unlock::{EnrolledFactor, FactorId, SshKeyId, UnlockProof};
use zeroize::Zeroizing;

use super::VaultStore;
use crate::duress::DuressPair;
use crate::header::{self, VaultHeader};
use crate::{VaultError, VaultKey};

/// The master key of the vault `header` belongs to, by `proof`.
pub(super) fn master_key(
    proof: &UnlockProof,
    header: &VaultHeader,
) -> Result<LockedBox<32>, VaultError> {
    match proof {
        UnlockProof::Passphrase(passphrase) => {
            // Always both derivations: an open takes as long whether a
            // duress passphrase is armed or not.
            let duress = crate::duress::matches(passphrase, header)?;
            let master = header.open_with_passphrase(passphrase);
            if duress {
                return Err(VaultError::Duress);
            }
            master
        }
        UnlockProof::Factor { id, secret } => header.open_with_factor(id, secret),
    }
}

/// An open vault's header, and the key it wraps.
pub(super) struct Keyslots {
    pub(super) header: VaultHeader,
    pub(super) master: LockedBox<32>,
}

impl VaultStore {
    /// Refuse a header older than the last this vault saw, and remember a
    /// newer one.
    pub(super) fn check_generation(&self, generation: u64) -> Result<(), VaultError> {
        let seen = match self.get(&VaultKey::HeaderGeneration)? {
            Some(bytes) => {
                let bytes = bytes.as_slice().try_into();
                u64::from_le_bytes(bytes.map_err(|_| VaultError::Damaged)?)
            }
            None => 0,
        };
        match generation.cmp(&seen) {
            std::cmp::Ordering::Less => Err(VaultError::Tampered),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => {
                self.put(&VaultKey::HeaderGeneration, &generation.to_le_bytes())
            }
        }
    }

    /// Change the header: on disk first, then the vault remembers it. A crash
    /// between the two leaves a header newer than the one remembered, which
    /// the next open takes.
    pub(super) fn change_keyslots<T>(
        &self,
        change: impl FnOnce(&mut VaultHeader, &LockedBox<32>) -> Result<T, VaultError>,
    ) -> Result<T, VaultError> {
        let mut guard = self.keyslots.lock();
        let keyslots = guard
            .as_mut()
            .ok_or_else(|| VaultError::Schema("a device vault has no factors".into()))?;
        let mut header = keyslots.header.clone();
        let changed = change(&mut header, &keyslots.master)?;
        header::rewrite(&self.path, &header)?;
        keyslots.header = header;
        self.check_generation(keyslots.header.generation())?;
        Ok(changed)
    }

    /// Let `factor` open this vault, by its `secret`.
    ///
    /// # Errors
    /// [`VaultError::TooManyFactors`], or the header or vault was not written.
    pub fn enrol_factor(&self, factor: &EnrolledFactor, secret: &[u8]) -> Result<(), VaultError> {
        let sealing = self.sealing_key()?;
        // The name goes first: one without a factor is never listed.
        match factor {
            EnrolledFactor::SshKey { id, public_key } => {
                self.put(&name_of(id), public_key.as_bytes())?;
            }
            EnrolledFactor::Keyring => {}
        }
        let id = factor.id();
        self.change_keyslots(|header, master| {
            header.add_factor(id, secret, master, &sealing)?;
            // Known to work before it is written.
            VaultHeader::decode(&header.encode())?
                .open_with_factor(&id, secret)
                .map(drop)
        })
    }

    /// The key a master key is sealed to each factor with.
    pub(super) fn sealing_key(&self) -> Result<Zeroizing<[u8; 32]>, VaultError> {
        let held = self
            .get(&VaultKey::KeyslotSealingKey)?
            .ok_or(VaultError::Damaged)?;
        let key: [u8; 32] = held
            .as_slice()
            .try_into()
            .map_err(|_| VaultError::Damaged)?;
        Ok(Zeroizing::new(key))
    }

    /// The factors that open this vault beside its passphrase, in the order
    /// they were enrolled.
    ///
    /// # Errors
    /// SQLite or AEAD.
    pub fn enrolled_factors(&self) -> Result<Vec<EnrolledFactor>, VaultError> {
        let ids: Vec<FactorId> = match self.keyslots.lock().as_ref() {
            Some(keyslots) => keyslots.header.factors().collect(),
            None => Vec::new(),
        };
        ids.into_iter()
            .map(|id| match id {
                FactorId::SshKey(id) => {
                    let name = self.get(&name_of(&id))?.ok_or(VaultError::Damaged)?;
                    let public_key =
                        String::from_utf8(name.to_vec()).map_err(|_| VaultError::Damaged)?;
                    Ok(EnrolledFactor::SshKey { id, public_key })
                }
                FactorId::Keyring => Ok(EnrolledFactor::Keyring),
            })
            .collect()
    }

    /// Arm or disarm the duress passphrase.
    ///
    /// # Errors
    /// The header or vault was not written.
    pub fn set_duress(&self, pair: &DuressPair) -> Result<(), VaultError> {
        self.change_keyslots(|header, master| {
            pair.write(header);
            header.reseal(master);
            Ok(())
        })
    }
}

/// Where the vault keeps the public key of the SSH key `id`.
pub(super) fn name_of(id: &SshKeyId) -> VaultKey {
    VaultKey::SshKeyName {
        id: hex::encode(id),
    }
}

#[cfg(test)]
#[path = "keyslots_tests.rs"]
mod tests;
