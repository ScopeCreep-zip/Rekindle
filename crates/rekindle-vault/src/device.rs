//! The device vault (plan E3.2 S7d-keys.7, ADR 0022 rule 4): a second store
//! beside the identity vault for the secrets that belong to this device
//! only (`VaultKey::DeviceOpKey`, and the per-device owners moved here).
//! Identity export (`VaultStore::export_files`) never reads this one and
//! strips the device-scoped entries from its copy of the identity vault
//! (`VaultKey::is_device_scoped`, this vault's key among them), so a device
//! key never travels with an export and an imported identity enrols new keys.
//!
//! Its random 32-byte key is held in the identity vault under
//! `VaultKey::DeviceVaultSecret`, so one unlock opens both; it has no `.hdr`.
//! Whoever could read the identity vault could read that key, so it is
//! replaced whenever the identity vault's master key is ([`rekey`]).

use std::path::Path;

use zeroize::Zeroizing;

use crate::store::raw_keys;
use crate::{VaultError, VaultKey, VaultStore};

type Key = Zeroizing<[u8; 32]>;

fn held(identity: &VaultStore, at: &VaultKey) -> Result<Option<Key>, VaultError> {
    identity
        .get(at)?
        .map(|bytes| {
            let key: [u8; 32] = bytes
                .as_slice()
                .try_into()
                .map_err(|_| VaultError::Schema("device vault key is not 32 bytes".into()))?;
            Ok(Zeroizing::new(key))
        })
        .transpose()
}

fn random() -> Key {
    let mut key = Zeroizing::new([0u8; 32]);
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, key.as_mut_slice());
    key
}

/// Open this device's vault at `path` with the key `identity` holds,
/// right after the identity vault opened.
///
/// An identity vault holding no key and no device vault at `path` is a
/// first unlock on this device, an imported identity among them (the export
/// carries neither the key nor the file); a key with no file is an identity
/// vault copied without its device vault. Either mints a fresh key
/// and an empty device vault: this device is new to the identity, as ADR
/// 0022 rule 4 requires.
///
/// A change of key that was interrupted ([`rekey`]) is finished first.
///
/// # Errors
/// A device vault at `path` whose key the identity vault does not hold
/// ([`VaultError::WrongPassphrase`]: nothing can open it), or the vault
/// I/O, SQLite or AEAD failures.
pub fn open(identity: &VaultStore, path: &Path) -> Result<VaultStore, VaultError> {
    let current = held(identity, &VaultKey::DeviceVaultSecret)?;
    let next = held(identity, &VaultKey::DeviceVaultSecretNext)?;
    match (current, next) {
        (Some(from), Some(to)) if path.exists() => {
            let (old, new) = (raw_keys(&from), raw_keys(&to));
            let store = VaultStore::resume(path, (&old.0, old.1), (&new.0, new.1))?;
            promote(identity, &to)?;
            Ok(store)
        }
        (Some(key), None) if path.exists() => VaultStore::open_raw(path, &key, false),
        (None, _) if path.exists() => Err(VaultError::WrongPassphrase),
        (_, _) => {
            let key = random();
            let created = VaultStore::open_raw(path, &key, true)?;
            promote(identity, &key)?;
            Ok(created)
        }
    }
}

/// Move the open device vault to a new key, because the identity vault's
/// master key was replaced. The new key is in the identity vault before
/// anything is under it, so [`open`] finishes a move that was interrupted.
///
/// # Errors
/// No key is held, or a store was not written.
pub fn rekey(identity: &VaultStore, device: &mut VaultStore) -> Result<(), VaultError> {
    let from = held(identity, &VaultKey::DeviceVaultSecret)?.ok_or(VaultError::NotFound)?;
    let to = match held(identity, &VaultKey::DeviceVaultSecretNext)? {
        Some(to) => to,
        None => {
            let to = random();
            identity.put(&VaultKey::DeviceVaultSecretNext, to.as_slice())?;
            to
        }
    };
    let (old, new) = (raw_keys(&from), raw_keys(&to));
    device.encrypt_again(&old.0, &new.0, new.1)?;
    promote(identity, &to)
}

/// `key` is the device vault's key from now on.
fn promote(identity: &VaultStore, key: &Key) -> Result<(), VaultError> {
    identity.put(&VaultKey::DeviceVaultSecret, key.as_slice())?;
    identity.delete(&VaultKey::DeviceVaultSecretNext)
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;
