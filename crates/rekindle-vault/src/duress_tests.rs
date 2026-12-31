use super::*;
use crate::{header, VaultStore};
use rekindle_types::unlock::UnlockProof;

fn vault(dir: &tempfile::TempDir) -> (std::path::PathBuf, VaultStore) {
    let path = dir.path().join("a.vault");
    let (vault, _) = VaultStore::create(&path, "real").unwrap();
    (path, vault)
}

fn arm(vault: &VaultStore) {
    let pair = DuressPair::armed("duress", Stretch::default()).unwrap();
    vault.set_duress(&pair).unwrap();
}

fn open(path: &std::path::Path, passphrase: &str) -> Result<(), VaultError> {
    VaultStore::open(path, &UnlockProof::passphrase(passphrase)).map(drop)
}

#[test]
fn an_armed_duress_passphrase_opens_nothing_and_says_duress() {
    let dir = tempfile::TempDir::new().unwrap();
    let (path, vault) = vault(&dir);
    arm(&vault);
    assert!(matches!(open(&path, "duress"), Err(VaultError::Duress)));
    assert!(open(&path, "real").is_ok());
    assert!(matches!(
        open(&path, "other"),
        Err(VaultError::WrongPassphrase)
    ));
}

#[test]
fn disarming_forgets_it_and_the_header_stays_the_same_size() {
    let dir = tempfile::TempDir::new().unwrap();
    let (path, vault) = vault(&dir);
    let size = || std::fs::metadata(header::header_path(&path)).unwrap().len();
    let (before, unarmed_size) = (header::read(&path).unwrap(), size());
    arm(&vault);
    let armed = header::read(&path).unwrap();
    assert_eq!(armed.salt, before.salt, "the real salt is kept");
    assert_ne!(armed.duress_salt, before.duress_salt);
    assert_eq!(size(), unarmed_size);
    vault.set_duress(&DuressPair::unarmed()).unwrap();
    assert!(matches!(
        open(&path, "duress"),
        Err(VaultError::WrongPassphrase)
    ));
    assert_eq!(size(), unarmed_size);
    assert!(open(&path, "real").is_ok());
}

/// Timing parity (plan E7.1; research cross-check 2026-11-19 §6): the
/// duress passphrase, the real one and a wrong one each run the same
/// two Argon2id derivations, armed or not, so the KDF time (the cost
/// that dominates an open) does not tell them apart.
#[test]
fn every_open_runs_both_derivations_armed_or_not() {
    let stretches = |path: &std::path::Path, pass: &str| {
        header::STRETCHES.with(|n| n.set(0));
        let _ = open(path, pass);
        header::STRETCHES.with(std::cell::Cell::get)
    };
    let dir = tempfile::TempDir::new().unwrap();
    let (path, vault) = vault(&dir);
    let unarmed = [stretches(&path, "real"), stretches(&path, "other")];
    arm(&vault);
    let armed = [
        stretches(&path, "duress"),
        stretches(&path, "real"),
        stretches(&path, "other"),
    ];
    assert_eq!(unarmed, [2, 2]);
    assert_eq!(armed, [2, 2, 2]);
}
