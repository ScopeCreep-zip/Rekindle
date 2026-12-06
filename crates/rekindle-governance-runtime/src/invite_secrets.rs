//! Invite-secrets DHT record — modular indirection for invite payloads.
//!
//! An invite's encrypted `InviteSecrets` blob is several KB (route blob,
//! channel keys, MEK, slot seed) — far larger than the ~4 KB per-subkey cap
//! of the 255-slot governance SMPL record. Storing it inline in a
//! `GovernanceEntry::InviteCreated` subkey overflows schema validation, so
//! the blob lives in its own single-owner DFLT(1) record and governance
//! carries only the pointer (`secrets_record_key`). This mirrors the
//! pointer-indirection used by IPNS / Session / Matrix and the architecture's
//! own DFLT pointer records (§6, §line 180).

use crate::deps::{GovernanceRuntimeDeps, OpLanding};
use crate::error::GovernanceRuntimeError;

/// Create the invite-secrets DFLT record and write `encrypted_b64` into its
/// single owner subkey. Returns the record key for embedding in the
/// governance `InviteCreated` entry.
pub async fn publish_invite_secrets<D: GovernanceRuntimeDeps>(
    deps: &D,
    encrypted_b64: &str,
    landing: OpLanding,
) -> Result<String, GovernanceRuntimeError> {
    let pool = deps.record_port()?;
    let schema = rekindle_records::schema::invite_secrets();
    let (lease, record_key, owner) =
        tokio::time::timeout(landing.remaining(), pool.create(&schema, None))
            .await
            .map_err(|_| crate::apply::invite_timed_out())?
            .map_err(|e| GovernanceRuntimeError::Adapter(format!("create invite secrets: {e}")))?;
    let written = tokio::time::timeout(
        landing.remaining(),
        pool.set_and_wait(
            lease,
            0,
            encrypted_b64.as_bytes().to_vec(),
            Some(&owner),
            false,
        ),
    )
    .await;
    // Kept alive afterwards by the hydration republish's re-open
    // (`list_my_active_invite_secret_keys`), not by this borrow.
    pool.release(lease).await;
    written
        .map_err(|_| crate::apply::invite_timed_out())?
        .and_then(|outcome| outcome.require_stored(0))
        .map_err(|e| GovernanceRuntimeError::Adapter(format!("publish invite secrets: {e}")))?;
    Ok(record_key)
}

/// Read the encrypted `InviteSecrets` blob from the
/// invite-secrets record pointed to by a governance `InviteCreated` entry.
pub async fn fetch_invite_secrets<D: GovernanceRuntimeDeps>(
    deps: &D,
    record_key: &str,
) -> Result<String, GovernanceRuntimeError> {
    let bytes = crate::overflow::read_subkey(deps, record_key, 0, true)
        .await?
        .filter(|b| !b.is_empty())
        .ok_or_else(|| GovernanceRuntimeError::Adapter("invite-secrets record is empty".into()))?;
    String::from_utf8(bytes)
        .map_err(|e| GovernanceRuntimeError::Adapter(format!("invite-secrets not UTF-8: {e}")))
}
