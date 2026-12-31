//! `time_floors`: the newest time the node's time authority gave out or saw
//! in each community, DM and group, and for the Host's own streams, and the last
//! epoch it began there. A time
//! is written in the transaction that stores the message, and an epoch in the
//! one that stores what it begins, so neither is ever given out twice, even
//! when the wall clock was set back while the node was off.

use rekindle_types::epoch::Epoch;
use rekindle_types::hybrid_time::{HybridTime, TimeScope};
use rusqlite::{params, Connection};

use super::chain_entries::sql_seq;

/// Where the time authority goes on from in one scope.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Floor {
    /// The newest time given out or seen.
    pub time: HybridTime,
    /// The last epoch begun, `None` while there was none.
    pub epoch: Option<Epoch>,
}

fn columns(scope: &TimeScope) -> (&'static str, &str) {
    match scope {
        TimeScope::Community(id) => ("community", id),
        TimeScope::Dm(peer) => ("dm", peer),
        TimeScope::GroupDm(group) => ("group_dm", group),
        TimeScope::Host => ("host", ""),
    }
}

/// Raise the floor of `scope` to `time`. A lower time changes nothing, so
/// messages may be stored in any order.
///
/// # Errors
/// `time` does not fit a row, or the write failed.
pub fn raise(
    conn: &Connection,
    owner_key: &str,
    scope: &TimeScope,
    time: HybridTime,
) -> rusqlite::Result<()> {
    let (kind, id) = columns(scope);
    let wall_ms = sql_seq(time.wall_ms)?;
    conn.execute(
        "INSERT INTO time_floors (owner_key, kind, scope, wall_ms, tick) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT(owner_key, kind, scope) DO UPDATE SET wall_ms = ?4, tick = ?5 \
         WHERE (time_floors.wall_ms, time_floors.tick) < (?4, ?5)",
        params![owner_key, kind, id, wall_ms, time.tick],
    )?;
    Ok(())
}

/// Store the epoch begun in `scope` at `time`. Call it before what the epoch
/// begins is stored, or in the same transaction. Neither value moves back.
///
/// # Errors
/// A value does not fit a row, or the write failed.
pub fn begin_epoch(
    conn: &Connection,
    owner_key: &str,
    scope: &TimeScope,
    time: HybridTime,
    epoch: Epoch,
) -> rusqlite::Result<()> {
    raise(conn, owner_key, scope, time)?;
    let (kind, id) = columns(scope);
    conn.execute(
        "UPDATE time_floors SET epoch = ?4 \
         WHERE owner_key = ?1 AND kind = ?2 AND scope = ?3 \
           AND (epoch IS NULL OR epoch < ?4)",
        params![owner_key, kind, id, sql_seq(epoch.get())?],
    )?;
    Ok(())
}

/// Every floor of `owner_key`, for the time authority to go on from.
///
/// # Errors
/// The query failed, or a row is malformed.
pub fn all(conn: &Connection, owner_key: &str) -> rusqlite::Result<Vec<(TimeScope, Floor)>> {
    let mut stmt = conn.prepare(
        "SELECT kind, scope, wall_ms, tick, epoch FROM time_floors WHERE owner_key = ?1 \
         ORDER BY kind, scope",
    )?;
    let rows = stmt.query_map(params![owner_key], |row| {
        let kind: String = row.get(0)?;
        let id: String = row.get(1)?;
        let scope = match kind.as_str() {
            "community" => TimeScope::Community(id),
            "dm" => TimeScope::Dm(id),
            "group_dm" => TimeScope::GroupDm(id),
            "host" => TimeScope::Host,
            _ => {
                return Err(rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    format!("unknown time scope {kind}").into(),
                ))
            }
        };
        let time = HybridTime {
            wall_ms: crate::row::get_u64(row, 2)?,
            tick: row.get(3)?,
        };
        let epoch = epoch_at(row, 4)?;
        Ok((scope, Floor { time, epoch }))
    })?;
    rows.collect()
}

/// The nullable epoch in column `index`.
pub(crate) fn epoch_at(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Option<Epoch>> {
    row.get::<_, Option<i64>>(index)?
        .map(|_| crate::row::get_u64(row, index).map(Epoch::restored))
        .transpose()
}

#[cfg(test)]
#[path = "time_floors_tests.rs"]
mod tests;
