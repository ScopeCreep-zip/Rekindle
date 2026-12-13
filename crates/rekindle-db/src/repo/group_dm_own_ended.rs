//! `group_dm_own_ended` (#124): our own ended admissions to group DMs
//! (a declined invite, a group we left, an admission a grow re-admitted us
//! past), each a keyed digest of (group, creator, generation)
//! (`rekindle_crypto::group::own_ended::digest`), so a row names no group.
//! A row goes [`OWN_ENDED_MAX_AGE`] after it was ended ([`prune`], at the
//! next end and at unlock): the creator's
//! outbox gives up on a row that long after it queued it (`OUTBOX_DEADLINE`),
//! so no copy of an invite for that admission is still re-sent. The owner
//! of its behaviour is `rekindle-dm`
//! (`GroupDmDeps::{end_own_admission, own_admission_ended}`).

use std::time::Duration;

use rekindle_crypto::horizon::DELIVERY_HORIZON;
use rusqlite::{params, Connection};

/// How long an ended admission of ours is kept.
pub const OWN_ENDED_MAX_AGE: Duration = DELIVERY_HORIZON;

fn cutoff(now_ms: i64) -> i64 {
    now_ms.saturating_sub(i64::try_from(OWN_ENDED_MAX_AGE.as_millis()).unwrap_or(i64::MAX))
}

/// Delete every row past its age at `now_ms`, and how many went: run at
/// each [`end`] and once at unlock, so a row does not outlive its age on a
/// device that ends nothing more (fifth review of #124, finding 1).
///
/// # Errors
/// The database refused.
pub fn prune(conn: &Connection, owner_key: &str, now_ms: i64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM group_dm_own_ended WHERE owner_key = ?1 AND ended_at < ?2",
        params![owner_key, cutoff(now_ms)],
    )
}

/// Record `digest` as ended at `now_ms`, dropping every row past its age.
///
/// # Errors
/// The database refused.
pub fn end(
    conn: &Connection,
    owner_key: &str,
    digest: &[u8; 32],
    now_ms: i64,
) -> rusqlite::Result<()> {
    prune(conn, owner_key, now_ms)?;
    conn.execute(
        "INSERT INTO group_dm_own_ended (owner_key, digest, ended_at) VALUES (?1, ?2, ?3) \
         ON CONFLICT(owner_key, digest) DO UPDATE SET ended_at = excluded.ended_at",
        params![owner_key, digest.as_slice(), now_ms],
    )?;
    Ok(())
}

/// Whether `digest` is recorded as ended and not yet past its age.
///
/// # Errors
/// The database refused.
pub fn is_ended(
    conn: &Connection,
    owner_key: &str,
    digest: &[u8; 32],
    now_ms: i64,
) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM group_dm_own_ended \
         WHERE owner_key = ?1 AND digest = ?2 AND ended_at >= ?3)",
        params![owner_key, digest.as_slice(), cutoff(now_ms)],
        |row| row.get(0),
    )
}

#[cfg(test)]
#[path = "group_dm_own_ended_tests.rs"]
mod tests;
