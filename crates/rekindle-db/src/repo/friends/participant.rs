//! The dm participant records of each conversation (plan E2.5, MSR): the
//! `participant_record_key` (ours) and `peer_participant_record_key`
//! (theirs) columns of `friends`.

use rusqlite::{params, Connection, OptionalExtension as _};

/// The conversation takes a record of ours: a request we sent or an
/// accepted friend, never a blocked identity (a row an accept raced past a
/// block still gets none).
const TAKES: &str = "owner_key = ?1 AND public_key = ?2 \
     AND friendship_state IN ('pending_out', 'accepted') \
     AND NOT EXISTS (SELECT 1 FROM blocked_users b \
                     WHERE b.owner_key = ?1 AND b.public_key = ?2)";

/// Whether the conversation with `public_key` takes a participant record
/// of ours: a request we sent or an accepted friend, not blocked. A friend
/// we are removing gets none (decision 67 item 2): nothing is made for
/// them once the friendship ended.
///
/// # Errors
/// The query failed.
pub fn takes_participant_record(
    conn: &Connection,
    owner_key: &str,
    public_key: &str,
) -> rusqlite::Result<bool> {
    conn.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM friends WHERE {TAKES})"),
        params![owner_key, public_key],
        |row| row.get(0),
    )
}

/// Whether our chain `record_key` to `public_key` may be written: the
/// conversation takes a record ([`takes_participant_record`]) and that
/// record is the one stored for it now (a re-add's fresh record is not the
/// ended friendship's).
///
/// # Errors
/// The query failed.
pub fn writes_participant_record(
    conn: &Connection,
    owner_key: &str,
    public_key: &str,
    record_key: &str,
) -> rusqlite::Result<bool> {
    conn.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM friends WHERE {TAKES} AND participant_record_key = ?3)"
        ),
        params![owner_key, public_key, record_key],
        |row| row.get(0),
    )
}

/// Store our participant record for the conversation with `public_key`.
/// Whether a friend row took it: only one that
/// [`takes_participant_record`].
///
/// A new record is a new chain, numbered from 1: the `chain_entries` of
/// the record it replaces (an ended friendship's, or the one before an
/// identity rotation) go with it, so a cumulative `DmAck.through` on the
/// new chain maps to the new chain's rows only (live A/B finding 71: a
/// re-friend's entries were not noted under the old chain's seqs).
///
/// # Errors
/// The write failed; nothing changed.
pub fn set_participant_record_key(
    conn: &Connection,
    owner_key: &str,
    public_key: &str,
    record_key: &str,
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let changed = tx.execute(
        &format!(
            "UPDATE friends SET participant_record_key = ?3, dm_chain_head = 0 \
             WHERE {TAKES} AND participant_record_key IS NOT ?3"
        ),
        params![owner_key, public_key, record_key],
    )?;
    if changed > 0 {
        tx.execute(
            "DELETE FROM chain_entries WHERE owner_key = ?1 AND peer = ?2",
            params![owner_key, public_key],
        )?;
    }
    let held = changed > 0 || writes_participant_record(&tx, owner_key, public_key, record_key)?;
    tx.commit()?;
    Ok(held)
}

/// Store `public_key`'s participant record (their `StreamRecord`), for an
/// accepted friend only. Whether it changed the row.
///
/// # Errors
/// The write failed.
pub fn set_peer_participant_record_key(
    conn: &Connection,
    owner_key: &str,
    public_key: &str,
    record_key: &str,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE friends SET peer_participant_record_key = ?3 \
         WHERE owner_key = ?1 AND public_key = ?2 AND friendship_state = 'accepted' \
         AND peer_participant_record_key IS NOT ?3",
        params![owner_key, public_key, record_key],
    )?;
    Ok(changed > 0)
}

/// Our participant record for the conversation with `public_key`.
///
/// # Errors
/// The query failed.
pub fn participant_record_key(
    conn: &Connection,
    owner_key: &str,
    public_key: &str,
) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT participant_record_key FROM friends WHERE owner_key = ?1 AND public_key = ?2",
        params![owner_key, public_key],
        |row| row.get(0),
    )
    .optional()
    .map(Option::flatten)
}

/// `(public_key, record_key)` of every accepted friend whose participant
/// record we hold, or `public_key`'s alone when given.
///
/// # Errors
/// The query failed.
pub fn peer_participant_record_key(
    conn: &Connection,
    owner_key: &str,
    public_key: Option<&str>,
) -> rusqlite::Result<Vec<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT public_key, peer_participant_record_key FROM friends \
         WHERE owner_key = ?1 AND friendship_state = 'accepted' \
         AND peer_participant_record_key IS NOT NULL AND (?2 IS NULL OR public_key = ?2)",
    )?;
    let rows = stmt
        .query_map(params![owner_key, public_key], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect();
    rows
}

#[cfg(test)]
#[path = "participant_tests.rs"]
mod tests;
