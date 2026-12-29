//! Channel posts waiting for their channel's key (plan E3.2 S7l, F9-1): a
//! post composed before we hold the key is a `channel_post` row in state
//! `awaiting_key`, its echo the post's `messages` row (whose body is the
//! plaintext, in this SQLCipher database), until the key is installed and
//! the row is released to its write (`queued`), or it fails at its
//! deadline, or our departure discards it.

use rekindle_types::message::SendState;
use rusqlite::{params, Connection};

use super::{project, NewRow};

/// Hold `row`, just stored in the caller's transaction, until its channel's
/// key comes.
pub(super) fn hold(tx: &Connection, row: &NewRow<'_>) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE outbox SET state = 'awaiting_key' WHERE owner_key = ?1 AND client_id = ?2",
        params![row.owner_key, row.client_id],
    )?;
    Ok(())
}

/// Release the waiting post `client_id` to its stream: `queued`, due at
/// `now`, with `deadline` (its write's), its echo with it. Returns whether it was
/// waiting; a row another release took first, or none, is left alone, so
/// a post is written once.
///
/// # Errors
/// The write failed; nothing changed.
pub fn release_waiting(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    (now, deadline): (i64, i64),
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let released = tx.execute(
        "UPDATE outbox SET state = 'queued', next_at = ?3, deadline = ?4, wedge_reason = NULL \
         WHERE owner_key = ?1 AND client_id = ?2 AND state = 'awaiting_key'",
        params![owner_key, client_id, now, deadline],
    )? > 0;
    if released {
        project(&tx, owner_key, client_id, SendState::Queued)?;
    }
    tx.commit()?;
    Ok(released)
}
