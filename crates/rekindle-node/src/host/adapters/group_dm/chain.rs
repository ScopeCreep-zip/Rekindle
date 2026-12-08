//! Our group chain per group (plan E2.6, decided 2026-10-21): a
//! `dm_participant`-layout record owned by a random keypair only we hold,
//! carrying our `GroupContent` entries. It is made before the group (or our
//! accept) names it, single-flight per group, and its owner keypair is saved
//! to the vault under the group's id (a conversation, as a peer's key is
//! for a 1:1 chain) before the key leaves us.

use rekindle_transport::operations::dm::stream::ParticipantWriter;
use rekindle_transport::operations::friend::{FriendError, FriendHost};
use rekindle_vault::typed::owner_keys::{self, OwnerEntry};

use crate::host::adapters::friends::HostFriends;

fn saved(host: &HostFriends, group_id: &str) -> Result<Option<OwnerEntry>, FriendError> {
    let guard = host.ctx().vault.lock();
    let vault = guard.as_ref().ok_or(FriendError::Locked)?;
    owner_keys::load_participant_owner(vault, group_id)
        .map_err(|e| FriendError::Failed(format!("group chain owner not read: {e}")))
}

/// Our saved group chain for `group_id` (32 hex), when held; never makes
/// one.
///
/// # Errors
/// Locked, or the vault.
pub(crate) fn held(
    host: &HostFriends,
    group_id: &str,
) -> Result<Option<ParticipantWriter>, FriendError> {
    Ok(saved(host, group_id)?.map(|entry| ParticipantWriter {
        record_key: entry.record_key,
        writer: entry.keypair,
        created: false,
    }))
}

/// Our group chain for `group_id` (32 hex), made when none is saved; with
/// `of_held_group`, only for a group we hold, read under the gate a leave
/// commits under (defect 53).
///
/// # Errors
/// Locked, the network not ready, the vault, or (`of_held_group`) the
/// group is not held.
pub(crate) async fn writer(
    host: &HostFriends,
    group_id: &str,
    of_held_group: bool,
) -> Result<ParticipantWriter, FriendError> {
    let gate = host.stores().participant_gate(group_id);
    let _one = gate.lock().await;
    if let Some(entry) = saved(host, group_id)? {
        return Ok(ParticipantWriter {
            record_key: entry.record_key,
            writer: entry.keypair,
            created: false,
        });
    }
    if of_held_group {
        let id = rekindle_transport::operations::group_dm::parse_group_id(group_id)?;
        let held = host
            .group_dm()?
            .group(&id)
            .await
            .map_err(|_| FriendError::Failed("group not read".into()))?
            .is_some();
        if !held {
            return Err(FriendError::NotFound(
                "not a held group: no group chain is made".into(),
            ));
        }
    }
    let pool = host
        .node()?
        .require_records()
        .map_err(|e| FriendError::NotReady(format!("records: {e}")))?;
    // The empty HEAD is written before the key leaves us, so a reader
    // opening the record finds it (`chain::create_participant`).
    let (record_key, keypair) = rekindle_records::chain::create_participant(pool.as_ref())
        .await
        .map_err(|e| FriendError::NotReady(format!("group chain record: {e}")))?;
    {
        let guard = host.ctx().vault.lock();
        let vault = guard.as_ref().ok_or(FriendError::Locked)?;
        let entry = OwnerEntry {
            record_key: record_key.clone(),
            keypair: keypair.clone(),
        };
        owner_keys::persist_participant_owner(vault, group_id, &entry)
            .map_err(|e| FriendError::Failed(format!("group chain owner not saved: {e}")))?;
    }
    tracing::info!(group = %group_id, "group chain record created");
    Ok(ParticipantWriter {
        record_key,
        writer: keypair,
        created: true,
    })
}
