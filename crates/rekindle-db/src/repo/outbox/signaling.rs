//! Storage operations for ordered, call-scoped signaling work.

use rusqlite::{params, Connection, OptionalExtension as _};

use super::NewRow;

/// Count signaling stream cursors held for an owner.
///
/// # Errors
/// The cursor count could not be read.
pub fn count_cursors(conn: &Connection, owner: &str) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COUNT(*) FROM outbox_streams WHERE owner_key = ?1 AND stream LIKE 'signaling:%'",
        [owner],
        |row| row.get(0),
    )
}

/// Delete one exact signaling row and reclaim its stream cursor if idle.
///
/// # Errors
/// The row and cursor could not be updated atomically.
pub fn discard(conn: &Connection, owner: &str, client_id: &str) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let removed = discard_in(&tx, owner, client_id)?;
    tx.commit()?;
    Ok(removed)
}

/// Discard signaling work in the transaction that updates its call.
///
/// # Errors
/// The row or cursor could not be deleted.
pub fn discard_in(
    tx: &rusqlite::Transaction<'_>,
    owner: &str,
    client_id: &str,
) -> rusqlite::Result<bool> {
    let stream: Option<String> = tx
        .query_row(
            "DELETE FROM outbox WHERE owner_key = ?1 AND client_id = ?2 AND kind = 'signaling'
             RETURNING stream",
            params![owner, client_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(stream) = &stream {
        tx.execute(
            "DELETE FROM outbox_streams WHERE owner_key = ?1 AND stream = ?2
             AND NOT EXISTS (
                SELECT 1 FROM outbox WHERE owner_key = ?1 AND stream = ?2
             )",
            params![owner, stream],
        )?;
    }
    Ok(stream.is_some())
}

/// Supersede the outstanding work of this exact leg with terminal work.
/// An already queued terminal row keeps its original attempt schedule.
///
/// # Errors
/// The leg could not be replaced atomically.
pub fn supersede(tx: &rusqlite::Transaction<'_>, terminal: &NewRow<'_>) -> rusqlite::Result<()> {
    if terminal.kind != "signaling" {
        return Err(rusqlite::Error::InvalidQuery);
    }

    tx.execute(
        "DELETE FROM outbox WHERE owner_key = ?1 AND stream = ?2 AND kind = 'signaling'
         AND client_id <> ?3",
        params![terminal.owner_key, terminal.stream, terminal.client_id],
    )?;
    let queued = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM outbox WHERE owner_key = ?1 AND stream = ?2
         AND client_id = ?3 AND kind = 'signaling')",
        params![terminal.owner_key, terminal.stream, terminal.client_id],
        |row| row.get::<_, bool>(0),
    )?;
    if !queued {
        super::append(tx, terminal, None)?;
    }
    Ok(())
}
