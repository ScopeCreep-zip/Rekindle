//! What opens an identity besides its passphrase: the user's SSH keys and the
//! platform's keyring. The Host keeps the factors; the agent and the keyring
//! are this process's own (`rekindle_client::{ssh_agent, keyring}`), as they
//! are the terminal clients'.

use rekindle_client::keyring::Keyring;
use rekindle_client::ssh_agent::{enrolled_keys, SshAgent};
use rekindle_client::unlock::{self, FactorError};
use rekindle_ipc::protocol::{factor, identity};
use rekindle_types::dto::identity::IdentityView;
use rekindle_types::dto::{CommandError, Done};
use rekindle_types::unlock::{EnrolledFactor, FactorId, Factors};
use serde::Serialize;
use tauri::State;

use crate::host_call;
use crate::state::{AppState, SharedState};

/// An SSH key, as `ssh-add -l` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SshKeyView {
    pub fingerprint: String,
    pub comment: String,
}

/// The factors of the unlocked identity, and what else could be one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FactorsView {
    pub keyring: bool,
    pub ssh_keys: Vec<SshKeyView>,
    /// The keys the user's agent holds that are not enrolled and can be.
    /// Empty when no agent answers.
    pub agent_keys: Vec<SshKeyView>,
}

fn failed(why: impl Into<FactorError>) -> CommandError {
    refused(409, why.into().to_string())
}

fn refused(code: u32, message: impl Into<String>) -> CommandError {
    CommandError::Failed {
        code,
        message: message.into(),
        remediation: None,
    }
}

/// The factors of the unlocked identity (`factor::Query`).
async fn unlocked(state: &AppState) -> Result<Factors, CommandError> {
    let identity = host_call::ask(state, identity::Show)
        .await?
        .value
        .ok_or_else(|| refused(409, "no identity is unlocked"))?
        .public_key;
    Ok(host_call::ask(state, factor::Query { identity })
        .await?
        .value)
}

/// Unlock an identity with nothing typed, by the keyring or the SSH agent
/// (`identity::Unlock`); `None` when no factor of this user opens it.
#[tauri::command]
pub async fn unlock_by_factor(
    public_key: String,
    state: State<'_, SharedState>,
) -> Result<Done<Option<IdentityView>>, CommandError> {
    let identity = public_key;
    let query = factor::Query {
        identity: identity.clone(),
    };
    let factors = host_call::ask(&state, query).await?.value;
    let Some(proof) = unlock::prove(&factors).await.map_err(failed)? else {
        return Ok(Done {
            value: None,
            undo: None,
        });
    };
    let done = host_call::ask(&state, identity::Unlock { identity, proof }).await?;
    Ok(Done {
        value: Some(done.value),
        undo: done.undo,
    })
}

/// The unlocked identity's factors (`factor::List`), beside the keys the
/// user's agent offers.
#[tauri::command]
pub async fn list_factors(
    state: State<'_, SharedState>,
) -> Result<Done<FactorsView>, CommandError> {
    let listed = host_call::ask(&state, factor::List).await?;
    let keyring = listed.value.contains(&EnrolledFactor::Keyring);
    let enrolled = enrolled_keys(listed.value).map_err(failed)?;
    // An agent that is not there or does not answer has nothing to offer.
    let held = match SshAgent::connect().await {
        Ok(mut agent) => agent.keys().await.unwrap_or_default(),
        Err(_) => Vec::new(),
    };
    let agent_keys = held
        .iter()
        .filter(|key| key.can_unlock())
        .map(|key| SshKeyView {
            fingerprint: key.fingerprint(),
            comment: key.comment(),
        })
        .filter(|key| enrolled.iter().all(|e| e.fingerprint != key.fingerprint))
        .collect();
    let ssh_keys = enrolled
        .into_iter()
        .map(|key| SshKeyView {
            fingerprint: key.fingerprint,
            comment: key.comment,
        })
        .collect();
    Ok(Done {
        value: FactorsView {
            keyring,
            ssh_keys,
            agent_keys,
        },
        undo: listed.undo,
    })
}

/// Let the key `fingerprint` of the user's agent open the unlocked identity
/// (`factor::Enrol`, Protected).
#[tauri::command]
pub async fn enrol_ssh_key(
    fingerprint: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let factors = unlocked(&state).await?;
    let mut agent = SshAgent::connect().await.map_err(failed)?;
    let keys = agent.keys().await.map_err(failed)?;
    let key = keys
        .iter()
        .find(|key| key.fingerprint() == fingerprint)
        .ok_or_else(|| refused(404, "your SSH agent does not hold that key"))?;
    let request = agent.enrol(key, &factors).await.map_err(failed)?;
    host_call::ask(&state, request).await
}

/// Revoke the SSH key `fingerprint` (`factor::Revoke`, Protected).
#[tauri::command]
pub async fn revoke_ssh_key(
    fingerprint: String,
    state: State<'_, SharedState>,
) -> Result<Done<()>, CommandError> {
    let listed = host_call::ask(&state, factor::List).await?.value;
    let id = enrolled_keys(listed)
        .map_err(failed)?
        .into_iter()
        .find(|key| key.fingerprint == fingerprint)
        .ok_or_else(|| refused(404, "no such key opens this identity"))?
        .id;
    let factor = FactorId::SshKey(id);
    host_call::ask(&state, factor::Revoke { factor }).await
}

/// Let the platform's keyring open the unlocked identity (`factor::Enrol`,
/// Protected). The keyring holds its secret before the Host reviews it; until
/// the review commits, that secret opens nothing.
#[tauri::command]
pub async fn enrol_keyring(state: State<'_, SharedState>) -> Result<Done<()>, CommandError> {
    let factors = unlocked(&state).await?;
    let request = Keyring::platform().enrol(&factors).await.map_err(failed)?;
    host_call::ask(&state, request).await
}

/// Revoke the keyring (`factor::Revoke`, Protected). Once the review commits,
/// the window has [`forget_keyring`] drop the secret.
#[tauri::command]
pub async fn revoke_keyring(state: State<'_, SharedState>) -> Result<Done<()>, CommandError> {
    let factor = FactorId::Keyring;
    host_call::ask(&state, factor::Revoke { factor }).await
}

/// Drop the secret the keyring still holds after the factor was revoked. It
/// is refused while the keyring is enrolled: the factor would be listed and
/// could not work.
#[tauri::command]
pub async fn forget_keyring(state: State<'_, SharedState>) -> Result<Done<()>, CommandError> {
    let factors = unlocked(&state).await?;
    if factors.enrolled.contains(&FactorId::Keyring) {
        return Err(refused(409, "the keyring still opens this identity"));
    }
    Keyring::platform().forget(&factors).await.map_err(failed)?;
    Ok(Done {
        value: (),
        undo: None,
    })
}
