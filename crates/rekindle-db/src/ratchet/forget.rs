//! Ending sessions with a peer: all of them, the one an init opened, or
//! the established ones (our own unanswered initiations kept). The keys
//! a deletion or a replaced record drops are erased (I14, RV5 L2).

use rusqlite::{params, Connection};

use rekindle_crypto::signal::SessionRecord;

use super::{in_transaction, load, store, LocalParty, PeerAddress, RatchetError};
use crate::repo::identity_text;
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
    let (owner, peer) = (identity_text(owner), identity_text(peer));
    db.call(move |conn| {
        crate::erase::delete(
            conn,
            "DELETE FROM ratchet_sessions WHERE owner_key = ?1 AND peer_identity = ?2",
            params![owner, peer],
        )
        .map(|_| ())
    })
    .await
    .map_err(RatchetError::from)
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
        let shared: bool = conn.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM group_dm_peers WHERE owner_key = ?1 AND peer = ?2) \
             OR EXISTS (SELECT 1 FROM friends WHERE owner_key = ?1 AND public_key = ?2) \
             OR EXISTS (SELECT 1 FROM group_dms g, json_each(g.roster) m \
                        WHERE g.owner_key = ?1 AND json_extract(m.value, '$.identity') = ?2) \
             OR EXISTS (SELECT 1 FROM outbox WHERE owner_key = ?1 AND stream = ?3)",
            params![owner, peer, format!("friend_handshake:{peer}")],
            |row| row.get(0),
        )?;
        if shared || invited(conn, &owner, lists_peer.as_ref())? {
            return Ok(false);
        }
        crate::erase::delete(
            conn,
            "DELETE FROM ratchet_sessions WHERE owner_key = ?1 AND peer_identity = ?2",
            params![owner, peer],
        )?;
        conn.execute(
            "DELETE FROM group_dm_peers WHERE owner_key = ?1 AND peer = ?2",
            params![owner, peer],
        )?;
        Ok(true)
    })
    .await
}

/// Whether a held invite names the peer, as `lists_peer` reads its body.
fn invited(
    conn: &Connection,
    owner: &str,
    lists_peer: &(dyn Fn(&[u8]) -> bool + Send),
) -> Result<bool, RatchetError> {
    let mut stmt = conn.prepare("SELECT invite FROM group_dm_invites WHERE owner_key = ?1")?;
    let mut rows = stmt.query(params![owner])?;
    while let Some(row) = rows.next()? {
        if lists_peer(&row.get::<_, Vec<u8>>(0)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// End the session with `peer` that the PreKeyInit with `base_key` opened,
/// when it is the active one, and `true`; anything else changes nothing.
/// A group departure that removed no one (its admission already ended)
/// and arrived in an init from a member who is no friend of ours leaves
/// no session behind (plan E2.6): a later first contact of their new
/// admission must find none established, or it would be refused (ruling
/// Q1). Our own unanswered initiations stay ([`replace_record`]).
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
    in_transaction(db, move |conn| {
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

/// End every established session with `peer` (something of theirs
/// decrypted under it), keeping our own initiations they have not
/// answered, and whether one ended. A group member whose admission ended
/// may send us a fresh first contact, refused over an established session
/// (ruling Q1); a late copy of an init of ours that reaches them must
/// still find our side of it, or their answer dies for want of a session
/// (defect 83).
///
/// # Errors
/// The database refused.
pub async fn forget_established(
    db: &Db,
    local: &LocalParty,
    peer: &PeerAddress,
) -> Result<bool, RatchetError> {
    let (owner, now_ms, peer) = (local.owner(), local.now_ms, peer.clone());
    in_transaction(db, move |conn| {
        let record = load(conn, &owner, &peer)?;
        let kept = record.without_received();
        if kept.session_count() == record.session_count() {
            return Ok(false);
        }
        replace_record(conn, &owner, &peer, &kept, now_ms)?;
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
