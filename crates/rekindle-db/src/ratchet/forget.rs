//! Ending sessions with a peer: all of them, the one an init opened, or
//! archiving them all at a re-admission. The keys a deletion or a replaced
//! record drops are erased (I14, RV5 L2).

use rusqlite::{params, Connection};

use rekindle_crypto::signal::SessionRecord;

use super::{in_transaction, load, store, LocalParty, PeerAddress, RatchetError};
use crate::repo::{group_dm_peers, identity_text};
use crate::Db;

/// End every session with `peer`: a pairwise session with a former group
/// member who is no friend of ours (plan E2.6). Never a removal, block or
/// re-add of a friend, which keep their sessions (plan E2.5h). The deleted
/// keys are erased through `crate::erase`, so the WAL is truncated after
/// the commit.
///
/// # Errors
/// The database refused.
pub async fn forget(db: &Db, owner: &[u8; 32], peer: &[u8; 32]) -> Result<(), RatchetError> {
    let (owner, peer) = (*owner, PeerAddress::sole_device(*peer));
    super::tx::binding_transaction(db, owner, peer.clone(), move |conn| {
        crate::erase::delete(
            conn,
            "DELETE FROM ratchet_sessions WHERE owner_key = ?1 AND peer_identity = ?2",
            params![identity_text(&owner), identity_text(&peer.identity)],
        )?;
        Ok(())
    })
    .await
}

/// End every session with `peer` when a group opened them and nothing
/// shared needs them any more, and `true` (defect 83's bound). Every
/// condition is read in the transaction that deletes, so a friendship, a
/// roster, an invite or a queued handshake row committed before it keeps
/// the sessions and one committed after it finds them already gone:
/// - `peer` is marked a group's pairwise peer (`repo::group_dm_peers`), so
///   someone who is or was our friend never is (plan E2.5h);
/// - no friendship row of any state names them;
/// - no roster of a group we hold, and no held invite (`lists_peer` reads
///   an invite's encoded body), names them;
/// - none of our handshake rows to them is queued.
///
/// The mark goes with the sessions; the keys are erased.
///
/// # Errors
/// The database refused.
/// `owner` and `peer` are identity keys as hex text: no `LocalParty`
/// (whose random source each use forks) is needed to read and delete.
pub async fn forget_unshared(
    db: &Db,
    owner: String,
    peer: String,
    lists_peer: Box<dyn Fn(&[u8]) -> bool + Send>,
) -> Result<bool, RatchetError> {
    in_transaction(db, move |conn| {
        if group_dm_peers::still_shared(conn, &owner, &peer, lists_peer.as_ref())? {
            return Ok(false);
        }
        crate::erase::delete(
            conn,
            "DELETE FROM ratchet_sessions WHERE owner_key = ?1 AND peer_identity = ?2",
            params![owner, peer],
        )?;
        group_dm_peers::unmark(conn, &owner, &peer)?;
        Ok(true)
    })
    .await
}

/// End the session with `peer` that the PreKeyInit with `base_key` opened,
/// when it is the active one, and `true`; anything else changes nothing.
/// A group departure that removed no one (its admission already ended)
/// and arrived in an init from a member who is no friend of ours leaves
/// no session behind (plan E2.6): a later first contact of their new
/// admission must find none established, or it would be refused (ruling
/// Q1).
///
/// # Errors
/// The database refused.
pub async fn forget_opened_by(
    db: &Db,
    local: &LocalParty,
    peer: &PeerAddress,
    base_key: [u8; 32],
) -> Result<bool, RatchetError> {
    let (owner, now_ms, peer) = (local.owner(), local.now_ms, peer.clone());
    super::tx::binding_transaction(db, owner, peer.clone(), move |conn| {
        let record = load(conn, &owner, &peer)?;
        if record.active_base_key() != Some(&base_key) {
            return Ok(false);
        }
        replace_record(
            conn,
            &owner,
            &peer,
            &record.without_base_key(&base_key),
            now_ms,
        )?;
        Ok(true)
    })
    .await
}

/// Archive every session with `peer` (#124), and whether there was one: a
/// signed roster changed our admission to a group or theirs, so nothing of
/// the previous admission is sent on again ([`SessionRecord::archived`];
/// Sesame s3.2 demotes, never deletes, a superseded session). Our next
/// frame to them opens a fresh session. A late frame of theirs on an
/// archived one (their departure, framed before they heard of the
/// re-admission) still decrypts in place and never makes it active. The
/// archive's bound erases the oldest; a leave or decline deletes the whole
/// record ([`forget`], [`forget_unshared`]).
///
/// # Errors
/// The database refused.
pub async fn archive_previous_admission(
    db: &Db,
    local: &LocalParty,
    peer: &PeerAddress,
) -> Result<bool, RatchetError> {
    let (owner, now_ms, peer) = (local.owner(), local.now_ms, peer.clone());
    super::tx::binding_transaction(db, owner, peer.clone(), move |conn| {
        let record = load(conn, &owner, &peer)?;
        if record.is_empty() {
            return Ok(false);
        }
        replace_record(conn, &owner, &peer, &record.archived(), now_ms)?;
        Ok(true)
    })
    .await
}

/// Store `record` for `peer`, or delete the row when it holds no session;
/// the replaced keys are erased either way.
fn replace_record(
    conn: &Connection,
    owner: &[u8; 32],
    peer: &PeerAddress,
    record: &SessionRecord,
    now_ms: i64,
) -> Result<(), RatchetError> {
    if record.is_empty() {
        crate::erase::delete(
            conn,
            "DELETE FROM ratchet_sessions \
             WHERE owner_key = ?1 AND peer_identity = ?2 AND peer_device = ?3",
            params![
                identity_text(owner),
                identity_text(&peer.identity),
                peer.device
            ],
        )?;
    } else {
        store(conn, owner, peer, record, now_ms)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "forget_tests.rs"]
mod tests;
