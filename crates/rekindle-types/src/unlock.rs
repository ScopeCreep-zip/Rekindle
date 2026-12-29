//! What opens an identity, as a frontend sends it to the Host.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::passphrase::Passphrase;

/// The name a vault's header gives an SSH key: a hash that says nothing about
/// the key to whoever has only the header.
pub type SshKeyId = [u8; 32];

/// Proof that its sender may open an identity.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnlockProof {
    Passphrase(Passphrase),
    /// The signature an enrolled SSH key gave the identity's challenge. It is
    /// the same every time, so it is as secret as a passphrase.
    SshKey {
        id: SshKeyId,
        signature: Zeroizing<Vec<u8>>,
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
            Self::SshKey { .. } => "SshKey(<redacted>)",
        })
    }
}

/// An identity's factors besides its passphrase, readable while it is
/// locked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Factors {
    /// What an SSH key signs.
    pub challenge: Vec<u8>,
    /// The SSH keys enrolled.
    pub ssh_keys: Vec<SshKeyId>,
}

/// An SSH key that opens the unlocked identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrolledSshKey {
    pub id: SshKeyId,
    /// In OpenSSH's own form: algorithm, key, comment.
    pub public_key: String,
}
