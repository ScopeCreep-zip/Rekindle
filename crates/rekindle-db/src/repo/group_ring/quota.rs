//! Storage for fresh-start accounting on the identity that enforced it.

use rusqlite::{params, Connection, Transaction};

/// A group ring start and its directional invitee legs.
pub struct Start<'a> {
    pub owner: &'a str,
    pub group_id: &'a [u8; 16],
    pub call_id: &'a str,
    pub initiator: &'a str,
}

/// Distinct starts in this group, excluding the start being retried.
///
/// # Errors
/// The ledger could not be read.
pub fn group_starts(tx: &Transaction<'_>, start: &Start<'_>, after: i64) -> rusqlite::Result<u32> {
    tx.query_row(
        "SELECT COUNT(*) FROM (
            SELECT initiator, call_id FROM group_ring_starts
            WHERE owner_key = ?1 AND group_id = ?2 AND started_at > ?3
              AND (initiator <> ?4 OR call_id <> ?5)
            GROUP BY initiator, call_id
         )",
        params![
            start.owner,
            start.group_id,
            after,
            start.initiator,
            start.call_id
        ],
        |row| row.get(0),
    )
}

/// Starts on a directional initiator-to-invitee pair across all groups,
/// excluding this start.
///
/// # Errors
/// The ledger could not be read.
pub fn pair_starts(
    tx: &Transaction<'_>,
    start: &Start<'_>,
    invitee: &str,
    after: i64,
) -> rusqlite::Result<u32> {
    tx.query_row(
        "SELECT COUNT(*) FROM group_ring_starts
         WHERE owner_key = ?1 AND initiator = ?2 AND invitee = ?3 AND started_at > ?4
           AND (group_id <> ?5 OR call_id <> ?6)",
        params![
            start.owner,
            start.initiator,
            invitee,
            after,
            start.group_id,
            start.call_id
        ],
        |row| row.get(0),
    )
}

/// Charge admitted legs within the transaction that accepts the start.
/// Retrying a leg keeps its original timestamp.
///
/// # Errors
/// A ledger row could not be written.
pub fn charge(
    tx: &Transaction<'_>,
    start: &Start<'_>,
    invitees: &[String],
    now: i64,
) -> rusqlite::Result<()> {
    let mut insert = tx.prepare(
        "INSERT INTO group_ring_starts
         (owner_key, group_id, call_id, initiator, invitee, started_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT DO NOTHING",
    )?;
    for invitee in invitees {
        insert.execute(params![
            start.owner,
            start.group_id,
            start.call_id,
            start.initiator,
            invitee,
            now,
        ])?;
    }
    Ok(())
}

/// Drop every start at or before the rolling-window cutoff.
///
/// # Errors
/// The ledger could not be pruned.
pub fn prune(conn: &Connection, owner: &str, through: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM group_ring_starts WHERE owner_key = ?1 AND started_at <= ?2",
        params![owner, through],
    )
}
