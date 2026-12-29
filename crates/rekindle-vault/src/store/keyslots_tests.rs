use std::path::PathBuf;

use super::*;

const SIGNATURE: &[u8] = &[7; 64];

fn vault() -> (tempfile::TempDir, PathBuf, VaultStore) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.vault");
    let (vault, _) = VaultStore::create(&path, rekindle_test_fixtures::PASSPHRASE).unwrap();
    (dir, path, vault)
}

fn key(id: u8) -> EnrolledSshKey {
    EnrolledSshKey {
        id: [id; 32],
        public_key: format!("ssh-ed25519 key-{id}"),
    }
}

fn by_key(id: [u8; 32], signature: &[u8]) -> UnlockProof {
    UnlockProof::SshKey {
        id,
        signature: Zeroizing::new(signature.to_vec()),
    }
}

#[test]
fn a_key_opens_the_vault_until_it_is_taken_away() {
    let (_dir, path, vault) = vault();
    vault.enrol_key(&key(1), SIGNATURE).unwrap();
    vault.enrol_key(&key(2), &[8; 64]).unwrap();
    assert_eq!(vault.enrolled_keys().unwrap(), [key(1), key(2)]);
    let enrolled = std::fs::read(header::header_path(&path)).unwrap();
    drop(vault);

    let (mut opened, before) = VaultStore::open(&path, &by_key([1; 32], SIGNATURE)).unwrap();
    assert!(matches!(
        VaultStore::open(&path, &by_key([1; 32], &[9; 64])),
        Err(VaultError::WrongPassphrase)
    ));
    let after = opened.revoke_key(&[1; 32]).unwrap();
    assert_eq!(after.previous(), Some(before.as_bytes()));
    assert_ne!(after.as_bytes(), before.as_bytes());
    opened.settle().unwrap();
    assert_eq!(opened.enrolled_keys().unwrap(), [key(2)]);
    drop(opened);

    assert!(matches!(
        VaultStore::open(&path, &by_key([1; 32], SIGNATURE)),
        Err(VaultError::NoSuchKey)
    ));
    // The other factors go on working: nobody was asked for anything.
    let (_, by_other) = VaultStore::open(&path, &by_key([2; 32], &[8; 64])).unwrap();
    let passphrase = &UnlockProof::passphrase(rekindle_test_fixtures::PASSPHRASE);
    let (_, by_passphrase) = VaultStore::open(&path, passphrase).unwrap();
    assert_eq!(by_other.as_bytes(), after.as_bytes());
    assert_eq!(by_passphrase.as_bytes(), after.as_bytes());
    assert_eq!(by_passphrase.previous(), None);

    // The header from before still gives the key that was taken away the old
    // master key, and nothing is under that any more.
    std::fs::write(header::header_path(&path), enrolled).unwrap();
    for proof in [&by_key([1; 32], SIGNATURE), passphrase] {
        assert!(matches!(
            VaultStore::open(&path, proof),
            Err(VaultError::Damaged)
        ));
    }
}

#[test]
fn a_damaged_header_is_not_a_wrong_passphrase() {
    let (_dir, path, vault) = vault();
    drop(vault);
    let file = header::header_path(&path);
    let mut bytes = std::fs::read(&file).unwrap();
    // In the passphrase's wrap.
    bytes[150] ^= 1;
    std::fs::write(&file, bytes).unwrap();
    assert!(matches!(
        VaultStore::open(
            &path,
            &UnlockProof::passphrase(rekindle_test_fixtures::PASSPHRASE)
        ),
        Err(VaultError::Damaged)
    ));
}

#[test]
fn an_export_opens_with_the_passphrase_only() {
    let (dir, _, vault) = vault();
    vault.enrol_key(&key(1), SIGNATURE).unwrap();
    let (bytes, header) = vault.export_files().unwrap();
    let copy = dir.path().join("copy.vault");
    VaultStore::import_files(&copy, &bytes, &header).unwrap();
    assert!(matches!(
        VaultStore::open(&copy, &by_key([1; 32], SIGNATURE)),
        Err(VaultError::NoSuchKey)
    ));
    let passphrase = &UnlockProof::passphrase(rekindle_test_fixtures::PASSPHRASE);
    let (opened, _) = VaultStore::open(&copy, passphrase).unwrap();
    assert_eq!(opened.enrolled_keys().unwrap(), []);
    assert_eq!(opened.get(&name_of(&[1; 32])).unwrap(), None);
}
