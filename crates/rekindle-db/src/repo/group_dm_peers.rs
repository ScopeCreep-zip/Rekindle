//! `group_dm_peers` (defect 83): the peers whose pairwise session a group
//! opened while they were not our friend. A friendship row deletes the mark
//! (the schema's trigger); [`crate::ratchet::forget_unshared`] reads it
//! and deletes it with the sessions it ends.

use rusqlite::{params, Connection};

/// Mark `peer` as a group's pairwise peer, unless a friendship row of any
/// state names them.
///
/// # Errors
/// The database refused.
pub fn mark(conn: &Connection, owner_key: &str, peer: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO group_dm_peers (owner_key, peer) \
         SELECT ?1, ?2 WHERE NOT EXISTS \
         (SELECT 1 FROM friends WHERE owner_key = ?1 AND public_key = ?2)",
        params![owner_key, peer],
    )?;
    Ok(())
}

/// Every marked peer.
///
/// # Errors
/// The database refused.
pub fn all(conn: &Connection, owner_key: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT peer FROM group_dm_peers WHERE owner_key = ?1 ORDER BY peer")?;
    let rows = stmt.query_map(params![owner_key], |row| row.get(0))?;
    rows.collect()
}

/// Whether anything still shared with `peer` keeps their sessions
/// ([`crate::ratchet::forget_unshared`] reads it in the transaction that
/// deletes): `peer` is not marked, or a friendship row of any state, a
/// roster of a group we hold, a held invite (`lists_peer` reads an
/// invite's encoded body) or a queued handshake row of ours names them.
///
/// # Errors
/// The database refused.
pub fn still_shared(
    conn: &Connection,
    owner_key: &str,
    peer: &str,
    lists_peer: &(dyn Fn(&[u8]) -> bool + Send),
) -> rusqlite::Result<bool> {
    let shared: bool = conn.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM group_dm_peers WHERE owner_key = ?1 AND peer = ?2) \
         OR EXISTS (SELECT 1 FROM friends WHERE owner_key = ?1 AND public_key = ?2) \
         OR EXISTS (SELECT 1 FROM group_dms g, json_each(g.roster) m \
                    WHERE g.owner_key = ?1 AND json_extract(m.value, '$.identity') = ?2) \
         OR EXISTS (SELECT 1 FROM outbox WHERE owner_key = ?1 AND stream = ?3)",
        params![owner_key, peer, format!("friend_handshake:{peer}")],
        |row| row.get(0),
    )?;
    if shared {
        return Ok(true);
    }
    let mut stmt = conn.prepare("SELECT invite FROM group_dm_invites WHERE owner_key = ?1")?;
    let mut rows = stmt.query(params![owner_key])?;
    while let Some(row) = rows.next()? {
        if lists_peer(&row.get::<_, Vec<u8>>(0)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Delete `peer`'s mark (with the sessions it bounded).
///
/// # Errors
/// The database refused.
pub fn unmark(conn: &Connection, owner_key: &str, peer: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM group_dm_peers WHERE owner_key = ?1 AND peer = ?2",
        params![owner_key, peer],
    )?;
    Ok(())
}

#[cfg(test)]
#[path = "group_dm_peers_tests.rs"]
mod tests;
