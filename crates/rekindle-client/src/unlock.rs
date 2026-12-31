//! Opening an identity with nothing typed, the same for every frontend: by
//! the platform's keyring, or by the user's SSH agent.

use rekindle_ipc::protocol::factor;
use rekindle_types::unlock::{Factors, UnlockProof};

use crate::keyring::{Keyring, KeyringError};
use crate::ssh_agent::{self, AgentError};
use crate::DaemonClient;

/// Why a factor that is enrolled gave no proof.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FactorError {
    #[error(transparent)]
    Keyring(#[from] KeyringError),
    #[error(transparent)]
    Agent(#[from] AgentError),
}

/// The proof by which a factor of this user opens `identity`; `None` when no
/// factor can.
///
/// # Errors
/// As [`prove`].
pub async fn proof(
    client: &DaemonClient,
    identity: &str,
) -> Result<Option<UnlockProof>, FactorError> {
    let query = factor::Query {
        identity: identity.to_owned(),
    };
    // A Host that does not say has no factor to offer: the passphrase is
    // asked for, and its answer tells what is wrong.
    match client.ask(query).await {
        Ok(factors) => prove(&factors).await,
        Err(_) => Ok(None),
    }
}

/// The proof that opens the identity `factors` are of; `None` when no factor
/// of this user can. The keyring is asked first: it is on this machine, while
/// an agent may ask its user to touch a key.
///
/// # Errors
/// None gave a proof, and one of them should have.
pub async fn prove(factors: &Factors) -> Result<Option<UnlockProof>, FactorError> {
    let by_keyring = Keyring::platform().prove(factors).await;
    if let Ok(Some(proof)) = by_keyring {
        return Ok(Some(proof));
    }
    match (by_keyring, ssh_agent::proof(factors).await) {
        (_, Ok(Some(proof))) => Ok(Some(proof)),
        (Err(why), _) => Err(why.into()),
        (Ok(_), Err(why)) => Err(why.into()),
        (Ok(_), Ok(None)) => Ok(None),
    }
}
