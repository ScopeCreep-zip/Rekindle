//! The platform's keyring as a factor: the Secret Service on Linux, the
//! Keychain on macOS, the Credential Manager on Windows.
//!
//! The keyring keeps a random secret and the vault's header a keyslot locked
//! under it, so neither opens the identity alone. The order of the two writes
//! decides what an interruption leaves. Enrolling writes the keyring first,
//! and revoking takes the keyslot away first: what can be left over is a
//! secret that opens nothing, never a factor that is listed and cannot work,
//! nor one that was taken away and still does. A secret left over is used
//! again by the next enrolment.
//!
//! The entry is named by a hash of the vault's challenge. It says nothing
//! about the identity to whoever lists the keyring, and it stays the same when
//! the identity's key is rotated.

use std::time::Duration;

use keyring_manager::{KeyringError as StoreError, KeyringManager};
use rekindle_ipc::protocol::factor;
use rekindle_types::domains;
use rekindle_types::unlock::{EnrolledFactor, FactorId, Factors, UnlockProof, KEYRING_SECRET_LEN};
use zeroize::Zeroizing;

const APPLICATION: &str = "rekindle";
const SERVICE: &str = "identity";

/// How long the keyring has: it may ask its user to unlock it first.
const KEYRING_DEADLINE: Duration = Duration::from_secs(60);

/// Why the keyring did not do what was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum KeyringError {
    #[error("the system keyring is locked or not available")]
    Unavailable,
    #[error("the system keyring did not answer in time")]
    TimedOut,
    #[error("the system keyring's entry for this identity is not valid")]
    Invalid,
}

/// Where the secrets are kept.
#[derive(Debug, Clone)]
pub struct Keyring(Store);

#[derive(Debug, Clone)]
enum Store {
    Platform,
    #[cfg(test)]
    Memory(tests::Entries),
}

impl Store {
    /// Run `work` on the entry `name`.
    fn with<T>(
        &self,
        name: &str,
        work: impl FnOnce(&mut dyn keyring_manager::Keyring) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        match self {
            Self::Platform => {
                KeyringManager::new_secure(APPLICATION)?.with_keyring(SERVICE, name, work)
            }
            #[cfg(test)]
            Self::Memory(entries) => work(&mut entries.entry(name)),
        }
    }
}

impl Keyring {
    /// The keyring of the user this process runs as.
    #[must_use]
    pub fn platform() -> Self {
        Self(Store::Platform)
    }

    /// The proof that opens the identity `factors` are of; `None` when the
    /// keyring is not enrolled for it, or holds nothing for it any more.
    ///
    /// # Errors
    /// The keyring did not answer, or answered with something else.
    pub async fn prove(&self, factors: &Factors) -> Result<Option<UnlockProof>, KeyringError> {
        if !factors.enrolled.contains(&FactorId::Keyring) {
            return Ok(None);
        }
        let secret = self.secret(factors).await?;
        Ok(secret.map(|secret| UnlockProof::Factor {
            id: FactorId::Keyring,
            secret,
        }))
    }

    /// The request that enrols the keyring for the identity `factors` are of.
    /// Its secret is in the keyring when this returns.
    ///
    /// # Errors
    /// The keyring did not answer, or does not give back what it was given.
    pub async fn enrol(&self, factors: &Factors) -> Result<factor::Enrol, KeyringError> {
        let held = match self.secret(factors).await {
            // It opens nothing as it is, so a new one takes its place.
            Err(KeyringError::Invalid) => None,
            held => held?,
        };
        let secret = if let Some(held) = held {
            held
        } else {
            let fresh = Zeroizing::new(rekindle_utils::random::bytes(KEYRING_SECRET_LEN));
            let kept = Zeroizing::new(hex::encode(&*fresh));
            self.with_entry(factors, move |entry| entry.set_value(&kept))
                .await?;
            if self.secret(factors).await?.as_ref() != Some(&fresh) {
                return Err(KeyringError::Invalid);
            }
            fresh
        };
        Ok(factor::Enrol {
            factor: EnrolledFactor::Keyring,
            secret,
        })
    }

    /// Forget the secret of the identity `factors` are of, once the Host has
    /// revoked the factor.
    ///
    /// # Errors
    /// The keyring did not answer. What it still holds opens nothing.
    pub async fn forget(&self, factors: &Factors) -> Result<(), KeyringError> {
        self.with_entry(factors, |entry| match entry.delete_value() {
            Err(StoreError::NoPasswordFound) => Ok(()),
            deleted => deleted,
        })
        .await
    }

    async fn secret(&self, factors: &Factors) -> Result<Option<Zeroizing<Vec<u8>>>, KeyringError> {
        let kept = self
            .with_entry(factors, |entry| match entry.get_value() {
                Ok(kept) => Ok(Some(Zeroizing::new(kept))),
                Err(StoreError::NoPasswordFound) => Ok(None),
                Err(e) => Err(e),
            })
            .await?;
        let Some(kept) = kept else { return Ok(None) };
        let secret = Zeroizing::new(hex::decode(&*kept).map_err(|_| KeyringError::Invalid)?);
        if secret.len() == KEYRING_SECRET_LEN {
            Ok(Some(secret))
        } else {
            Err(KeyringError::Invalid)
        }
    }

    /// Run `work` on the entry of the vault `factors` are of.
    ///
    /// The platforms' keyrings block, and one that waits for its user cannot
    /// be interrupted. So it has a thread of its own, which neither holds up
    /// the runtime nor keeps the program from ending.
    async fn with_entry<T: Send + 'static>(
        &self,
        factors: &Factors,
        work: impl FnOnce(&mut dyn keyring_manager::Keyring) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, KeyringError> {
        let name = blake3::Hasher::new_derive_key(domains::VAULT_KEYRING_ENTRY)
            .update(&factors.challenge)
            .finalize()
            .to_hex();
        let store = self.0.clone();
        let (answer, answered) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("keyring".into())
            .spawn(move || {
                // Nobody waits any more once the deadline has passed.
                let _ = answer.send(store.with(name.as_str(), work));
            })
            .map_err(|_| KeyringError::Unavailable)?;
        match tokio::time::timeout(KEYRING_DEADLINE, answered).await {
            Err(_) => Err(KeyringError::TimedOut),
            Ok(Ok(Ok(done))) => Ok(done),
            // Why is the platform's own text, which can name the entry.
            Ok(Ok(Err(_)) | Err(_)) => Err(KeyringError::Unavailable),
        }
    }
}

#[cfg(test)]
#[path = "keyring_tests.rs"]
mod tests;
