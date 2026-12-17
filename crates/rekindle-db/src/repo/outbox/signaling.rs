//! Storage operations for ordered, call-scoped signaling work.

use rusqlite::{params, Connection, OptionalExtension as _};

use super::NewRow;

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

/// Discard all signaling streams for one call before adding terminal work.
///
/// # Errors
/// A row or its stream cursor could not be deleted.
pub fn discard_call(
    tx: &rusqlite::Transaction<'_>,
    owner: &str,
    call: &str,
) -> rusqlite::Result<()> {
    for row in super::prefix_rows(tx, owner, &format!("signaling:{call}:"))? {
        discard_in(tx, owner, &row.client_id)?;
    }
    Ok(())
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

/// Bring the unsettled signaling work addressed to `peer` forward to `now`:
/// a route to `peer` was installed, so work deferred for want of one is
/// attempted at once rather than at its backoff. Streams end with the peer
/// they are addressed to (`signaling:<call>:…:<peer>`). The rows brought
/// forward.
///
/// # Errors
/// The rows could not be updated.
pub fn bring_forward(
    conn: &Connection,
    owner: &str,
    peer: &str,
    now: i64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE outbox SET next_at = ?3
         WHERE owner_key = ?1 AND kind = 'signaling' AND state IN ('queued', 'sent')
           AND next_at > ?3 AND next_at < deadline
           AND stream LIKE 'signaling:%'
           AND substr(stream, -length(?2) - 1) = ':' || ?2",
        params![owner, peer, now],
    )
}
