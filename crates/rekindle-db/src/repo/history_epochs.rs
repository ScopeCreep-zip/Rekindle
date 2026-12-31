//! `history_epochs`: every epoch in which this store's history was served, one
//! for each unlock. A page cursor names the epoch it was given in. One from an
//! earlier unlock is served, since places keep their meaning for as long as the
//! store does. One this store never gave out comes from another history (the
//! data was erased, or replaced by an older copy) and is not.

use rekindle_types::epoch::Epoch;
use rekindle_types::history_place::{HistoryCursor, HistoryPlace};
use rusqlite::{params, Connection};

use super::chain_entries::sql_seq;

/// Record that `owner_key`'s history is served in `epoch` from now on.
///
/// # Errors
/// The epoch does not fit a row or was given out before, or the write failed.
pub fn begin(conn: &Connection, owner_key: &str, epoch: Epoch) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO history_epochs (owner_key, epoch) VALUES (?1, ?2)",
        params![owner_key, sql_seq(epoch.get())?],
    )?;
    Ok(())
}

/// A page to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenPage {
    /// The epoch the page is served in.
    pub epoch: Epoch,
    /// Read what stands before this place; the newest messages when `None`.
    pub before: Option<HistoryPlace>,
}

/// Judge the place a reader says it is at, before it is given anything. `None`
/// when the cursor's epoch is not one of this history's: the reader starts
/// again.
///
/// # Errors
/// The query failed, or no epoch of this history has begun.
pub fn open(
    conn: &Connection,
    owner_key: &str,
    cursor: Option<HistoryCursor>,
) -> rusqlite::Result<Option<OpenPage>> {
    if let Some(cursor) = &cursor {
        // An epoch no column can hold was never given out by this store.
        let Ok(claimed) = sql_seq(cursor.epoch.get()) else {
            return Ok(None);
        };
        let known: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM history_epochs WHERE owner_key = ?1 AND epoch = ?2)",
            params![owner_key, claimed],
            |row| row.get(0),
        )?;
        if !known {
            return Ok(None);
        }
    }
    let epoch = conn.query_row(
        "SELECT epoch FROM history_epochs WHERE owner_key = ?1 ORDER BY epoch DESC LIMIT 1",
        params![owner_key],
        |row| crate::row::get_u64(row, 0).map(Epoch::restored),
    )?;
    Ok(Some(OpenPage {
        epoch,
        before: cursor.map(|cursor| cursor.place),
    }))
}

#[cfg(test)]
#[path = "history_epochs_tests.rs"]
mod tests;
