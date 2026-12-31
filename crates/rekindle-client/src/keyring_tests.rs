use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;

use super::*;

/// A keyring of this test's own.
#[derive(Debug, Clone, Default)]
pub(super) struct Entries(Arc<Mutex<HashMap<String, String>>>);

pub(super) struct Entry {
    entries: Entries,
    name: String,
}

impl Entries {
    pub(super) fn entry(&self, name: &str) -> Entry {
        Entry {
            entries: self.clone(),
            name: name.to_owned(),
        }
    }
}

impl keyring_manager::Keyring for Entry {
    fn set_value(&mut self, value: &str) -> Result<(), StoreError> {
        let mut entries = self.entries.0.lock();
        entries.insert(self.name.clone(), value.to_owned());
        Ok(())
    }

    fn get_value(&self) -> Result<String, StoreError> {
        let entries = self.entries.0.lock();
        (entries.get(&self.name).cloned()).ok_or(StoreError::NoPasswordFound)
    }

    fn delete_value(&mut self) -> Result<(), StoreError> {
        let mut entries = self.entries.0.lock();
        (entries.remove(&self.name).map(drop)).ok_or(StoreError::NoPasswordFound)
    }
}

fn factors(challenge: u8, enrolled: &[FactorId]) -> Factors {
    Factors {
        challenge: vec![challenge; 32],
        enrolled: enrolled.to_vec(),
    }
}

fn keyring() -> Keyring {
    Keyring(Store::Memory(Entries::default()))
}

#[tokio::test]
async fn what_was_enrolled_proves_that_identity_until_it_is_forgotten() {
    let keyring = keyring();
    let none = factors(1, &[]);
    let enrolled = factors(1, &[FactorId::Keyring]);
    assert_eq!(keyring.prove(&enrolled).await, Ok(None));

    let request = keyring.enrol(&none).await.unwrap();
    assert_eq!(request.factor, EnrolledFactor::Keyring);
    assert_eq!(request.secret.len(), KEYRING_SECRET_LEN);
    let proof = UnlockProof::Factor {
        id: FactorId::Keyring,
        secret: request.secret.clone(),
    };
    assert_eq!(keyring.prove(&enrolled).await, Ok(Some(proof)));
    // Not enrolled, it is not even asked; another identity has no entry.
    assert_eq!(keyring.prove(&none).await, Ok(None));
    let other = factors(2, &[FactorId::Keyring]);
    assert_eq!(keyring.prove(&other).await, Ok(None));

    keyring.forget(&enrolled).await.unwrap();
    assert_eq!(keyring.prove(&enrolled).await, Ok(None));
    keyring.forget(&enrolled).await.unwrap();
}

/// An enrolment the Host never took leaves a secret; the next one uses it, so
/// a keyslot that was written after all still opens.
#[tokio::test]
async fn a_secret_left_over_is_used_again() {
    let keyring = keyring();
    let first = keyring.enrol(&factors(1, &[])).await.unwrap();
    let second = keyring.enrol(&factors(1, &[])).await.unwrap();
    assert_eq!(first.secret, second.secret);
}

#[tokio::test]
async fn an_entry_that_is_no_secret_is_said_and_then_replaced() {
    let keyring = keyring();
    let enrolled = factors(1, &[FactorId::Keyring]);
    keyring
        .with_entry(&enrolled, |entry| entry.set_value("not hex"))
        .await
        .unwrap();
    assert_eq!(keyring.prove(&enrolled).await, Err(KeyringError::Invalid));
    keyring.enrol(&enrolled).await.unwrap();
    assert!(matches!(keyring.prove(&enrolled).await, Ok(Some(_))));
}
