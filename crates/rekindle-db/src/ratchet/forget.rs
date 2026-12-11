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
            "DELETE FROM ratchet_sessions WHERE owner_key = ?1 AND peer_identity = ?2",
            params![identity_text(owner), identity_text(&peer.identity)],
        )?;
    } else {
        store(conn, owner, peer, record, now_ms)?;
    }
    Ok(())
}
