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

#[cfg(test)]
#[path = "group_dm_peers_tests.rs"]
mod tests;
