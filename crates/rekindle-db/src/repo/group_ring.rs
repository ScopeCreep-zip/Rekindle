//! Live application replay markers for group rings.

use rusqlite::{params, Connection, OptionalExtension as _};

pub mod quota;
pub mod suppressed;

/// The storage key and canonical binding of an authenticated ring.
pub struct RingReplayClaim<'a> {
    pub owner: &'a str,
    pub group_id: &'a [u8; 16],
    pub call_id: &'a str,
    pub initiator: &'a str,
    /// Canonical encoding of the complete immutable offer binding.
    pub binding: &'a [u8],
    pub expires_at: i64,
}

/// The result of recording a claim or cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Fresh,
    FreshCancel,
    Unpresented,
    Presented,
    Cancelled,
    Rejected,
}

/// Record the claim before publication, or mark it terminal. The caller can
/// reserve quota in the same transaction before committing a new marker.
///
/// # Errors
/// The marker could not be read or written.
pub fn record(
    tx: &rusqlite::Transaction<'_>,
    replay: &RingReplayClaim<'_>,
    now: i64,
    cancel: bool,
) -> rusqlite::Result<Recorded> {
    if replay.expires_at <= now {
        return Ok(Recorded::Rejected);
    }
    let scope = params![
        replay.owner,
        replay.group_id,
        replay.call_id,
        replay.initiator
    ];
    let existing = tx
        .query_row(
            "SELECT binding, expires_at, cancelled, presented FROM group_ring_replay
             WHERE owner_key = ?1 AND group_id = ?2 AND call_id = ?3 AND initiator = ?4",
            scope,
            |row| {
                Ok((
                    row.get::<_, Vec<u8>>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, bool>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?;

    if let Some((binding, expires, cancelled, presented)) = existing {
        if expires != replay.expires_at || binding != replay.binding {
            return Ok(Recorded::Rejected);
        }
        if cancel && !cancelled {
            tx.execute(
                "UPDATE group_ring_replay SET cancelled = 1
                 WHERE owner_key = ?1 AND group_id = ?2 AND call_id = ?3 AND initiator = ?4",
                scope,
            )?;
        }
        return Ok(if cancelled || cancel {
            Recorded::Cancelled
        } else if presented {
            Recorded::Presented
        } else {
            Recorded::Unpresented
        });
    }

    tx.execute(
        "INSERT INTO group_ring_replay
         (owner_key, group_id, call_id, initiator, binding, expires_at, cancelled)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            replay.owner,
            replay.group_id,
            replay.call_id,
            replay.initiator,
            replay.binding,
            replay.expires_at,
            cancel,
        ],
    )?;
    Ok(if cancel {
        Recorded::FreshCancel
    } else {
        Recorded::Fresh
    })
}

/// Mark a live claim as presented.
///
/// # Errors
/// The marker could not be updated.
pub fn present(conn: &Connection, replay: &RingReplayClaim<'_>) -> rusqlite::Result<bool> {
    conn.execute(
        "UPDATE group_ring_replay SET presented = 1
         WHERE owner_key = ?1 AND group_id = ?2 AND call_id = ?3 AND initiator = ?4
         AND binding = ?5 AND expires_at = ?6 AND cancelled = 0",
        params![
            replay.owner,
            replay.group_id,
            replay.call_id,
            replay.initiator,
            replay.binding,
            replay.expires_at
        ],
    )
    .map(|rows| rows == 1)
}

/// Delete replay markers whose original expiry has passed.
///
/// # Errors
/// The deletion failed.
pub fn prune(conn: &Connection, owner: &str, now: i64) -> rusqlite::Result<usize> {
    suppressed::prune(conn, owner, now)?;
    conn.execute(
        "DELETE FROM group_ring_replay WHERE owner_key = ?1 AND expires_at <= ?2",
        params![owner, now],
    )
}

/// The next stored ring or quota deadline.
///
/// # Errors
/// The deadline could not be read.
pub fn next_prune(conn: &Connection, owner: &str, window: i64) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT MIN(at) FROM (
            SELECT MIN(expires_at) at FROM group_ring_replay WHERE owner_key = ?1
            UNION ALL
            SELECT MIN(started_at) + ?2 FROM group_ring_starts WHERE owner_key = ?1
            UNION ALL
            SELECT MIN(expires_at) FROM group_ring_local_calls WHERE owner_key = ?1
        )",
        params![owner, window],
        |row| row.get(0),
    )
}
