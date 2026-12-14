//! Durable local ring legs without signaling work.

use rusqlite::{params, Connection, Transaction};

/// Store a locally suppressed leg with its immutable offer data.
///
/// # Errors
/// The leg could not be written.
pub fn insert(
    tx: &Transaction<'_>,
    owner: &str,
    call: &str,
    leg: &[u8],
    expires: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO group_ring_suppressed (owner_key, call_id, leg, expires_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![owner, call, leg, expires],
    )?;
    Ok(())
}

/// Read the saved suppressed legs, including deadlines missed during shutdown.
///
/// # Errors
/// The legs could not be read.
pub fn load(conn: &Connection, owner: &str) -> rusqlite::Result<Vec<(Vec<u8>, i64)>> {
    let mut query =
        conn.prepare("SELECT leg, expires_at FROM group_ring_suppressed WHERE owner_key = ?1")?;
    let rows = query.query_map([owner], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

/// Drop all suppressed legs of a closed or expired call.
///
/// # Errors
/// The legs could not be deleted.
pub fn discard(conn: &Connection, owner: &str, call: &str) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM group_ring_suppressed WHERE owner_key = ?1 AND call_id = ?2",
        params![owner, call],
    )?;
    Ok(())
}
