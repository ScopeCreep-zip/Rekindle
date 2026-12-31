//! What opens an identity, as a frontend sends it to the Host.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::passphrase::Passphrase;

/// The name a vault's header gives an SSH key: a hash that says nothing about
/// the key to whoever has only the header.
pub type SshKeyId = [u8; 32];

/// The length of the random secret the platform's keyring keeps.
pub const KEYRING_SECRET_LEN: usize = 32;

/// What opens an identity besides its passphrase. Each gives a secret that is
/// the same every time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FactorId {
    /// An SSH key: its secret is the signature it gives the identity's
    /// challenge.
    SshKey(SshKeyId),
    /// The platform's keyring: its secret is random, and kept there.
    Keyring,
}

/// Proof that its sender may open an identity.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnlockProof {
    Passphrase(Passphrase),
    /// An enrolled factor's secret, which is as secret as a passphrase.
    Factor {
        id: FactorId,
        secret: Zeroizing<Vec<u8>>,
    },
}

impl UnlockProof {
    /// The proof a passphrase is.
    pub fn passphrase(passphrase: impl Into<Passphrase>) -> Self {
        Self::Passphrase(passphrase.into())
    }
}

/// Never what opens the identity.
impl std::fmt::Debug for UnlockProof {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Passphrase(_) => "Passphrase(<redacted>)",
            Self::Factor { .. } => "Factor(<redacted>)",
        })
    }
}

/// An identity's factors besides its passphrase, readable while it is
/// locked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Factors {
    /// What an SSH key signs, and what the keyring's entry is named from.
    pub challenge: Vec<u8>,
    /// The factors enrolled.
    pub enrolled: Vec<FactorId>,
}

/// A factor that opens the unlocked identity, as its owner is shown it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EnrolledFactor {
    SshKey {
        id: SshKeyId,
        /// In OpenSSH's own form: algorithm, key, comment.
        public_key: String,
    },
    Keyring,
}

impl EnrolledFactor {
    #[must_use]
    pub fn id(&self) -> FactorId {
        match self {
            Self::SshKey { id, .. } => FactorId::SshKey(*id),
            Self::Keyring => FactorId::Keyring,
        }
    }
}
