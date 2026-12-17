//! Durable local ring legs without signaling work.

use rusqlite::{params, Connection, Transaction};

/// Shared metadata needed to restore the selected legs of a suppressed call.
pub struct SuppressedRing {
    pub call: String,
    pub group: [u8; 16],
    pub nonce: [u8; 16],
    pub kind: u8,
    pub selection: String,
    pub roster_digest: [u8; 32],
    pub expires: i64,
}

/// Store a call header and the references to its suppressed legs.
/// # Errors
/// The header or a leg could not be written.
pub fn insert(
    tx: &Transaction<'_>,
    owner: &str,
    ring: &SuppressedRing,
    legs: &[u8],
) -> rusqlite::Result<()> {
    if legs.is_empty() {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO group_ring_local_calls
         (owner_key, call_id, group_id, nonce, kind, selection, roster_digest, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            owner,
            ring.call,
            ring.group,
            ring.nonce,
            ring.kind,
            ring.selection,
            ring.roster_digest,
            ring.expires
        ],
    )?;
    for leg in legs {
        tx.execute(
            "INSERT INTO group_ring_suppressed (owner_key, call_id, leg, expires_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![owner, ring.call, leg, ring.expires],
        )?;
    }
    Ok(())
}

/// Read the legs whose original deadline has yet to pass.
/// # Errors
/// The legs could not be read.
pub fn load(
    conn: &Connection,
    owner: &str,
    now: i64,
) -> rusqlite::Result<Vec<(SuppressedRing, u8)>> {
    let mut query = conn.prepare(
        "SELECT c.call_id, c.group_id, c.nonce, c.kind, c.selection,
                c.roster_digest, c.expires_at, s.leg
         FROM group_ring_local_calls c
         JOIN group_ring_suppressed s USING (owner_key, call_id)
         WHERE s.owner_key = ?1 AND s.expires_at > ?2",
    )?;
    let rows = query.query_map(params![owner, now], |row| {
        Ok((
            SuppressedRing {
                call: row.get(0)?,
                group: row.get(1)?,
                nonce: row.get(2)?,
                kind: row.get(3)?,
                selection: row.get(4)?,
                roster_digest: row.get(5)?,
                expires: row.get(6)?,
            },
            row.get(7)?,
        ))
    })?;
    rows.collect()
}

/// Drop a closed call and all its suppressed leg references.
/// # Errors
/// The call could not be deleted.
pub fn discard(conn: &Connection, owner: &str, call: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM group_ring_local_calls WHERE owner_key = ?1 AND call_id = ?2",
        params![owner, call],
    )?;
    Ok(())
}

/// Drop expired calls and all their suppressed leg references.
/// # Errors
/// The expired calls could not be deleted.
pub(super) fn prune(conn: &Connection, owner: &str, now: i64) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM group_ring_local_calls WHERE owner_key = ?1 AND expires_at <= ?2",
        params![owner, now],
    )?;
    Ok(())
}
