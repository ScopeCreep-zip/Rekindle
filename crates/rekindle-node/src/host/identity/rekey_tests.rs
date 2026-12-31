use rekindle_test_fixtures::PASSPHRASE;
use rekindle_types::unlock::{EnrolledFactor, FactorId, UnlockProof};
use rekindle_vault::typed::device_keys::{load_device_op_key, store_device_op_key};
use rekindle_vault::AppDbKey;
use zeroize::Zeroizing;

use super::finish;
use crate::host::fixture::Fixture;
use crate::host::identity::{create, lock, unlock, IdentityError};

const GONE: [u8; 32] = [1; 32];
const STAYS: [u8; 32] = [2; 32];

fn by_key(id: [u8; 32]) -> UnlockProof {
    UnlockProof::Factor {
        id: FactorId::SshKey(id),
        secret: Zeroizing::new(vec![id[0]; 64]),
    }
}

/// An unlocked identity that two SSH keys open, with a key in this device's
/// vault. Returns its public key.
async fn with_two_keys(f: &Fixture) -> String {
    let rng = rekindle_utils::random::OsRandom;
    let made = create(&f.root, &f.stores(), None, PASSPHRASE, 1, &rng)
        .await
        .unwrap();
    for id in [GONE, STAYS] {
        let key = EnrolledFactor::SshKey {
            id,
            public_key: format!("ssh-ed25519 key-{}", id[0]),
        };
        let vault = f.vault.lock();
        vault
            .as_ref()
            .unwrap()
            .enrol_factor(&key, &[id[0]; 64])
            .unwrap();
    }
    store_device_op_key(f.device_vault.lock().as_ref().unwrap(), "c1", &[4; 32]).unwrap();
    made.public_key
}

/// The vault's part of taking `GONE` away: what the request does first.
fn take_away(f: &Fixture) -> AppDbKey {
    f.vault
        .lock()
        .as_mut()
        .unwrap()
        .revoke_factor(&FactorId::SshKey(GONE))
        .unwrap()
}

/// Nothing is left to finish, the key that stays opens everything, and the
/// key that went opens nothing.
async fn settled(f: &Fixture, pk: &str, before: &[u8; 32]) {
    assert!(!f.vault.lock().as_ref().unwrap().is_unfinished());
    lock(&f.stores()).await;
    assert!(matches!(
        rekindle_db::open(&f.root.identity_db(pk), before),
        Err(rekindle_db::DbError::WrongKey)
    ));
    assert!(matches!(
        unlock(&f.root, &f.stores(), pk, &by_key(GONE), 2).await,
        Err(IdentityError::FactorRefused)
    ));
    unlock(&f.root, &f.stores(), pk, &by_key(STAYS), 3)
        .await
        .unwrap();
    let device = f.device_vault.lock();
    let held = load_device_op_key(device.as_ref().unwrap(), "c1").unwrap();
    assert_eq!(held.as_deref(), Some(&[4; 32]));
}

#[tokio::test]
async fn taking_a_key_away_moves_everything_to_new_keys() {
    let f = Fixture::new();
    let pk = with_two_keys(&f).await;
    let key = take_away(&f);
    let before = *key.previous().unwrap();
    finish(&f.root, &f.stores(), &pk, key.moving_to())
        .await
        .unwrap();
    settled(&f, &pk, &before).await;
}

#[tokio::test]
async fn stopped_after_the_vault_the_next_unlock_finishes_it() {
    let f = Fixture::new();
    let pk = with_two_keys(&f).await;
    let key = take_away(&f);
    let before = *key.previous().unwrap();
    drop(key);
    lock(&f.stores()).await;
    unlock(&f.root, &f.stores(), &pk, &by_key(STAYS), 2)
        .await
        .unwrap();
    settled(&f, &pk, &before).await;
}
