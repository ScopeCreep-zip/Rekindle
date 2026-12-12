//! Our dm participant records (plan E2.5, MSR): one DFLT record per
//! conversation, owned by a random keypair only we hold. Its chain carries
//! our stream to that peer. Created on the first frame to them; the owner
//! keypair is saved to the vault (`VaultKey::DmParticipantOwner`) before
//! the record key is stored in `friends.participant_record_key`, so a
//! stored key always has its writer. The record is made locally, so the
//! first hints never wait on the network; its empty `HEAD` lands before its
//! key is sent (the `StreamRecord` row waits on
//! `rekindle_records::chain::publish_participant`), so a sent key always
//! names a record a reader finds.

use rekindle_transport::operations::dm::stream::ParticipantWriter;
use rekindle_transport::operations::friend::{
    session_owner, FriendError, FriendHost, ParticipantGate,
};
use rekindle_vault::typed::owner_keys::{self, OwnerEntry};
use rekindle_vault::VaultKey;

use super::HostFriends;

fn saved(host: &HostFriends, peer: &str) -> Result<Option<OwnerEntry>, FriendError> {
    let guard = host.ctx().vault.lock();
    let vault = guard.as_ref().ok_or(FriendError::Locked)?;
    owner_keys::load_participant_owner(vault, peer)
        .map_err(|e| FriendError::Failed(format!("participant owner not read: {e}")))
}

/// Our stored record for `peer` with the writer saved for it, when both
/// are held; nothing is created.
pub(super) async fn held(
    host: &HostFriends,
    peer: &str,
) -> Result<Option<ParticipantWriter>, FriendError> {
    let owner = session_owner(host)?;
    let db = host.db()?;
    let p = peer.to_string();
    let stored = db
        .call(move |conn| rekindle_db::repo::friends::participant_record_key(conn, &owner, &p))
        .await
        .map_err(|e| FriendError::Failed(format!("read participant record: {e}")))?;
    Ok(match (stored, saved(host, peer)?) {
        (Some(record_key), Some(entry)) if entry.record_key == record_key => {
            Some(ParticipantWriter {
                record_key,
                writer: entry.keypair,
                created: false,
            })
        }
        _ => None,
    })
}

/// Our record for `peer`, created when none is stored, or replaced when
/// the stored one has no writer saved for this conversation (the peer's
/// identity rotated: their row moved to the new key, the vault entry did
/// not). A created record's key goes to the peer (`created`).
///
/// Single-flight per peer: the check and the creation run under the
/// peer's gate (`FriendStores::participant_gate`), so of two concurrent
/// first frames (or a frame and a rotation's re-key) one creates the
/// record and the other awaits it and uses it; a rotation replaces the
/// record exactly once.
pub(super) async fn writer(
    host: &HostFriends,
    gate: &ParticipantGate,
) -> Result<ParticipantWriter, FriendError> {
    let peer = gate.peer();
    if let Some(ours) = held(host, peer).await? {
        return Ok(ours);
    }
    let owner = session_owner(host)?;
    let db = host.db()?;
    // Nothing for a friend we are removing or have forgotten (decision 67
    // item 2): an entry appended after the removal fails here.
    let (o, p) = (owner.clone(), peer.to_string());
    let takes = db
        .call(move |conn| rekindle_db::repo::friends::takes_participant_record(conn, &o, &p))
        .await
        .map_err(|e| FriendError::Failed(format!("read friendship: {e}")))?;
    if !takes {
        return Err(not_a_friend());
    }
    let pool = host
        .node()?
        .require_records()
        .map_err(|e| FriendError::NotReady(format!("records: {e}")))?;
    // Created locally (Veilid writes nothing at create, 0.5.8
    // `storage_manager/create_record.rs`), so this works with our DHT
    // offline; the empty HEAD lands before the key is sent (module doc).
    let (lease, record_key, keypair) = pool
        .create(&rekindle_records::schema::dm_participant(), None)
        .await
        .map_err(|e| FriendError::NotReady(format!("participant record: {e}")))?;
    pool.release(lease).await;
    {
        let guard = host.ctx().vault.lock();
        let vault = guard.as_ref().ok_or(FriendError::Locked)?;
        let entry = OwnerEntry {
            record_key: record_key.clone(),
            keypair: keypair.clone(),
        };
        owner_keys::persist_participant_owner(vault, peer, &entry)
            .map_err(|e| FriendError::Failed(format!("participant owner not saved: {e}")))?;
    }
    let (p, k) = (peer.to_string(), record_key.clone());
    let kept = db
        .call(move |conn| {
            rekindle_db::repo::friends::set_participant_record_key(conn, &owner, &p, &k)
        })
        .await
        .map_err(|e| FriendError::Failed(format!("store participant record: {e}")))?;
    if !kept {
        // The row ended while the record was made: the writer saved above
        // names nothing stored, so it goes too.
        forget(host, peer);
        return Err(not_a_friend());
    }
    tracing::info!(peer = %peer, "dm participant record created");
    Ok(ParticipantWriter {
        record_key,
        writer: keypair,
        created: true,
    })
}

/// No participant record is made for a conversation that is not a sent
/// request or an accepted friendship.
fn not_a_friend() -> FriendError {
    FriendError::NotFound("not a friend: no dm participant record is made".into())
}

/// Forget our record for `peer`: its writer goes from the vault when the
/// peer's row does (decision 67 item 2: a request's chain record, named
/// before any consent, is never written again once the request ends
/// unanswered; a removed friend's goes at the removal). The record itself
/// holds no lease of ours: each write releases it.
///
/// The pool's re-sends of that record's landed writes go first (finding
/// 1 of the second #113 review): a republish carries the writer it was
/// given and takes no gate, so after the ending it would write the chain
/// again for up to its window. `conversation` is a peer's key or, for a
/// group chain, the group's id (the vault variant is shared).
pub(super) fn forget(host: &HostFriends, conversation: &str) {
    let guard = host.ctx().vault.lock();
    let Some(vault) = guard.as_ref() else {
        return;
    };
    match owner_keys::load_participant_owner(vault, conversation) {
        Ok(Some(entry)) => {
            if let Ok(pool) = host.node().and_then(|node| {
                node.require_records()
                    .map_err(|e| FriendError::NotReady(format!("records: {e}")))
            }) {
                let subkeys: Vec<u32> =
                    (0..u32::from(rekindle_types::dht_layout::dm_participant::SUBKEY_COUNT))
                        .collect();
                pool.cancel_republish(&entry.record_key, &subkeys);
            }
        }
        Ok(None) => return,
        Err(e) => tracing::warn!(error = %e, "dm participant owner keypair not read"),
    }
    if let Err(e) = owner_keys::forget_participant_owner(vault, conversation) {
        tracing::warn!(error = %e, "dm participant owner keypair not forgotten");
    }
}

/// The record key of the writer saved for `conversation`, if any.
pub(super) fn saved_key(host: &HostFriends, conversation: &str) -> Option<String> {
    let guard = host.ctx().vault.lock();
    let vault = guard.as_ref()?;
    match owner_keys::load_participant_owner(vault, conversation) {
        Ok(entry) => entry.map(|e| e.record_key),
        Err(e) => {
            tracing::warn!(error = %e, "dm participant owner keypair not read");
            None
        }
    }
}

/// Forget every saved chain writer whose conversation ended or no longer
/// writes its record (decision 67 item 2, #113 invariant I4), each under
/// its gate ([`rekindle_transport::operations::friend::forget_ended`]): one
/// that a failed creation left after saving it, one a locked vault kept at
/// its ending, one whose removal or leave a restart cut short after the
/// row went, or one whose record key is no longer the conversation's.
/// Run when the outbox starts, after an unlock. Group chains share the
/// vault variant and are named by a 32-hex group id; a peer by 64 hex.
pub(super) async fn sweep(host: &HostFriends) {
    let peers: Vec<String> = {
        let guard = host.ctx().vault.lock();
        let Some(vault) = guard.as_ref() else {
            return;
        };
        let probe = VaultKey::DmParticipantOwner {
            conversation: String::new(),
        };
        match vault.list(probe.namespace()) {
            Ok(keys) => keys
                .into_iter()
                .filter_map(|k| match k {
                    VaultKey::DmParticipantOwner { conversation }
                        if matches!(conversation.len(), 32 | 64) =>
                    {
                        Some(conversation)
                    }
                    _ => None,
                })
                .collect(),
            Err(e) => return tracing::warn!(error = %e, "dm participant writers not listed"),
        }
    };
    for peer in peers {
        rekindle_transport::operations::friend::forget_ended(host, &peer).await;
    }
}

#[cfg(test)]
#[path = "participant_tests.rs"]
mod tests;
