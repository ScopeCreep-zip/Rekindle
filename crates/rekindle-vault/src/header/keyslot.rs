//! One recipient of the vault's master key: its lock, its public key and the
//! master key sealed to it. And the master key being replaced, sealed under
//! the one that replaces it.

use rand::RngCore;
use rekindle_secrets::hpke;
use rekindle_secrets::locked::LockedBox;
use rekindle_types::domains;
use zeroize::Zeroizing;

use super::MASTER_LEN;
use crate::error::VaultError;
use crate::seal::{self, NONCE_LEN};

const TAG_LEN: usize = 16;
/// Nonce, then a keyslot's private key, the sealing key's public half, and the
/// AES-GCM tag.
const LOCK_LEN: usize = NONCE_LEN + 64 + TAG_LEN;
/// The encapsulated key, then the master key and its tag.
const SEAL_LEN: usize = hpke::ENC_LEN + MASTER_LEN + hpke::TAG_LEN;
pub(super) const KEYSLOT_LEN: usize = LOCK_LEN + 32 + SEAL_LEN;
/// Nonce, then the replaced master key and its AES-GCM tag.
pub(super) const WRAP_LEN: usize = NONCE_LEN + MASTER_LEN + TAG_LEN;

fn hpke_failed(e: impl std::fmt::Display) -> VaultError {
    VaultError::Aead(e.to_string())
}

/// The header's record for one factor: a recipient of the master key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Keyslot {
    /// Its private key and the sealing key's public half, sealed under the
    /// key the factor gives.
    pub(super) lock: [u8; LOCK_LEN],
    pub(super) public: [u8; 32],
    /// The master key, sealed to `public`.
    pub(super) sealed: [u8; SEAL_LEN],
}

impl Keyslot {
    /// A new keyslot, locked under `key`. `aad` names it, so neither its lock
    /// nor its seal opens for another.
    pub(super) fn new(
        key: &[u8; 32],
        aad: &[u8],
        sealing: &[u8; 32],
        master: &[u8; MASTER_LEN],
    ) -> Result<Self, VaultError> {
        let mut private = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng.fill_bytes(&mut *private);
        let public = hpke::public_key(&private);
        let mut inside = Zeroizing::new([0u8; 64]);
        let (first, pinned) = inside.split_at_mut(32);
        first.copy_from_slice(&*private);
        pinned.copy_from_slice(&hpke::public_key(sealing));
        let (nonce, locked) = seal::seal(key, aad, &*inside)?;
        let mut lock = [0u8; LOCK_LEN];
        let (head, tail) = lock.split_at_mut(NONCE_LEN);
        head.copy_from_slice(&nonce);
        tail.copy_from_slice(&locked);
        let mut slot = Self {
            lock,
            public,
            sealed: [0u8; SEAL_LEN],
        };
        slot.seal(aad, sealing, master)?;
        Ok(slot)
    }

    /// Seal `master` to this keyslot. Needs nothing its factor protects.
    pub(super) fn seal(
        &mut self,
        aad: &[u8],
        sealing: &[u8; 32],
        master: &[u8; MASTER_LEN],
    ) -> Result<(), VaultError> {
        let sealed = hpke::seal_auth(
            sealing,
            &self.public,
            domains::VAULT_MASTER_SEAL,
            aad,
            master,
        )
        .map_err(hpke_failed)?;
        let (enc, ciphertext) = self.sealed.split_at_mut(hpke::ENC_LEN);
        enc.copy_from_slice(&sealed.enc);
        if ciphertext.len() != sealed.ciphertext.len() {
            return Err(VaultError::Aead("a seal of another length".into()));
        }
        ciphertext.copy_from_slice(&sealed.ciphertext);
        Ok(())
    }

    /// The master key, with the key the factor gives.
    pub(super) fn open(
        &self,
        key: &[u8; 32],
        aad: &[u8],
    ) -> Result<LockedBox<MASTER_LEN>, VaultError> {
        let (nonce, locked) = self.lock.split_at(NONCE_LEN);
        let inside =
            seal::open(key, aad, nonce, locked).map_err(|_| VaultError::WrongPassphrase)?;
        let (Some(private), Some(pinned)) = (
            inside.first_chunk::<32>(),
            inside.get(32..).and_then(|rest| rest.first_chunk::<32>()),
        ) else {
            return Err(VaultError::Damaged);
        };
        let (enc, ciphertext) = self.sealed.split_at(hpke::ENC_LEN);
        // The lock opened, so the factor is the right one. A seal it does not
        // accept was not made by this vault.
        let master = hpke::open_auth(
            private,
            pinned,
            domains::VAULT_MASTER_SEAL,
            aad,
            enc,
            ciphertext,
        )
        .map_err(|_| VaultError::Tampered)?;
        if master.len() != MASTER_LEN {
            return Err(VaultError::Damaged);
        }
        Ok(LockedBox::new_with(|buf| buf.copy_from_slice(&master)))
    }
}

/// The master key being replaced, sealed under the one that replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wrap(pub(super) [u8; WRAP_LEN]);

impl Wrap {
    pub(super) fn seal(
        key: &[u8; 32],
        aad: &[u8],
        master: &[u8; MASTER_LEN],
    ) -> Result<Self, VaultError> {
        let (nonce, sealed) = seal::seal(key, aad, master)?;
        let mut out = [0u8; WRAP_LEN];
        let (head, tail) = out.split_at_mut(NONCE_LEN);
        head.copy_from_slice(&nonce);
        tail.copy_from_slice(&sealed);
        Ok(Self(out))
    }

    pub(super) fn open(
        &self,
        key: &[u8; 32],
        aad: &[u8],
    ) -> Result<LockedBox<MASTER_LEN>, VaultError> {
        let (nonce, sealed) = self.0.split_at(NONCE_LEN);
        let master = seal::open(key, aad, nonce, sealed).map_err(|_| VaultError::Damaged)?;
        if master.len() != MASTER_LEN {
            return Err(VaultError::Damaged);
        }
        Ok(LockedBox::new_with(|buf| buf.copy_from_slice(&master)))
    }
}
