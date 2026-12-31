use std::path::PathBuf;

use super::*;
use crate::{device, VaultKey};
use rekindle_types::unlock::{EnrolledFactor, FactorId, UnlockProof};
use zeroize::Zeroizing;

const SIGNATURE: &[u8] = &[7; 64];
const GONE: FactorId = FactorId::SshKey([1; 32]);

fn passphrase() -> UnlockProof {
    UnlockProof::passphrase(rekindle_test_fixtures::PASSPHRASE)
}

/// A vault that holds one entry and that one SSH key opens.
fn vault() -> (tempfile::TempDir, PathBuf, VaultStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.vault");
    let (vault, _) = VaultStore::create(&path, rekindle_test_fixtures::PASSPHRASE).unwrap();
    vault.put(&VaultKey::AuditTail, b"tail").unwrap();
    let key = EnrolledFactor::SshKey {
        id: [1; 32],
        public_key: "ssh-ed25519 gone".into(),
    };
    vault.enrol_factor(&key, SIGNATURE).unwrap();
    (dir, path, vault)
}

/// Write the header that takes the key away and stop there, as a crash right
/// after the commit leaves it. Returns the keys the change goes to.
fn commit_only(path: &Path, vault: &mut VaultStore) -> Keys {
    let sealing = vault.sealing_key().unwrap();
    let keyslots = vault.keyslots.get_mut().as_ref().unwrap();
    let (header, master) = keyslots
        .header
        .renewed(&GONE, &keyslots.master, &sealing)
        .unwrap();
    header::rewrite(path, &header).unwrap();
    derive_keys(&master)
}

fn tail(vault: &VaultStore) -> Option<Vec<u8>> {
    vault.get(&VaultKey::AuditTail).unwrap().map(|v| v.to_vec())
}

/// Open what an interruption left, finish it, and see that it is finished.
fn finishes(path: &Path) {
    let (opened, app) = VaultStore::open(path, &passphrase()).unwrap();
    assert!(opened.is_unfinished());
    assert!(app.previous().is_some());
    assert_eq!(tail(&opened), Some(b"tail".to_vec()));
    opened.settle().unwrap();
    drop(opened);

    let (opened, app) = VaultStore::open(path, &passphrase()).unwrap();
    assert!(!opened.is_unfinished());
    assert!(app.previous().is_none());
    assert_eq!(tail(&opened), Some(b"tail".to_vec()));
    assert!(matches!(
        VaultStore::open(
            path,
            &UnlockProof::Factor {
                id: GONE,
                secret: Zeroizing::new(SIGNATURE.to_vec()),
            }
        ),
        Err(VaultError::NoSuchFactor)
    ));
}

#[test]
fn stopped_after_the_header_it_is_finished_at_the_next_open() {
    let (_dir, path, mut vault) = vault();
    commit_only(&path, &mut vault);
    drop(vault);
    finishes(&path);
}

#[test]
fn stopped_between_the_entries_and_the_pages_it_is_finished_at_the_next_open() {
    let (_dir, path, mut vault) = vault();
    let to = commit_only(&path, &mut vault);
    vault.seal_again(&to.entry).unwrap();
    drop(vault);
    finishes(&path);
}

#[test]
fn a_second_change_waits_for_the_first() {
    let (_dir, path, mut vault) = vault();
    commit_only(&path, &mut vault);
    drop(vault);
    let (mut opened, _) = VaultStore::open(&path, &passphrase()).unwrap();
    assert!(matches!(
        opened.revoke_factor(&GONE),
        Err(VaultError::Unfinished | VaultError::NoSuchFactor)
    ));
    assert!(matches!(opened.export_files(), Err(VaultError::Unfinished)));
}

#[test]
fn this_devices_vault_moves_to_a_new_key_and_an_interrupted_move_is_finished() {
    let (dir, _, vault) = vault();
    let at = dir.path().join("a.device");
    let mut held = device::open(&vault, &at).unwrap();
    let entry = VaultKey::DeviceOpKey {
        community: "c".into(),
    };
    held.put(&entry, b"op").unwrap();
    let before = vault.get(&VaultKey::DeviceVaultSecret).unwrap().unwrap();
    let before: [u8; 32] = before.as_slice().try_into().unwrap();

    device::rekey(&vault, &mut held).unwrap();
    assert_eq!(held.get(&entry).unwrap().unwrap().to_vec(), b"op");
    drop(held);
    assert!(VaultStore::open_raw(&at, &before, false).is_err());
    assert_eq!(vault.get(&VaultKey::DeviceVaultSecretNext).unwrap(), None);

    // The next key is written and nothing else happened.
    vault
        .put(&VaultKey::DeviceVaultSecretNext, &[9; 32])
        .unwrap();
    let held = device::open(&vault, &at).unwrap();
    assert_eq!(held.get(&entry).unwrap().unwrap().to_vec(), b"op");
    drop(held);
    assert!(VaultStore::open_raw(&at, &[9; 32], false).is_ok());
    assert_eq!(vault.get(&VaultKey::DeviceVaultSecretNext).unwrap(), None);
}
