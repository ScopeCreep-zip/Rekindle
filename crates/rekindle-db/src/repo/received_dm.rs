//! A received direct or group message's stored time (threat model: no field a
//! sender claims decides on its own what the user sees). The node's time
//! authority has already placed the message: a time too far ahead counts from
//! its arrival. Here it is fitted into its sender's own stream: never earlier
//! than their message at the next lower place, never later than their message
//! at the next higher one. Within one sender, stream order is authoritative,
//! so a false time cannot reorder their own messages.

use rekindle_types::hybrid_time::HybridTime;
use rusqlite::{params, Connection, OptionalExtension as _};

use super::messages::{epoch_column, insert_dm, seq_column, time_of, NewDm, StoredDm};

/// The stored time of `dm`, a received message at the time the authority
/// placed it, fitted into its sender's stream.
///
/// # Errors
/// The query failed.
pub fn fitted_time(conn: &Connection, dm: &NewDm<'_>) -> rusqlite::Result<HybridTime> {
    if dm.stream_place.is_none() {
        return Ok(dm.time);
    }
    let (epoch, seq) = (epoch_column(dm.stream_place)?, seq_column(dm.stream_place)?);
    let bound = |op: &str, order: &str| -> rusqlite::Result<Option<HybridTime>> {
        conn.query_row(
            &format!(
                "SELECT timestamp, tick FROM messages WHERE owner_key = ?1 \
                 AND conversation_id = ?2 AND conversation_type = ?3 AND sender_key = ?4 \
                 AND (stream_epoch, stream_seq) {op} (?5, ?6) \
                 ORDER BY timestamp {order}, tick {order} LIMIT 1"
            ),
            params![
                dm.owner_key,
                dm.peer_key,
                dm.conversation_type.as_str(),
                dm.sender_key,
                epoch,
                seq
            ],
            time_of,
        )
        .optional()
    };
    let mut time = dm.time;
    if let Some(later) = bound(">", "ASC")? {
        time = time.min(later);
    }
    if let Some(earlier) = bound("<", "DESC")? {
        time = time.max(earlier);
    }
    Ok(time)
}

/// Store the received `dm` at its [`fitted_time`]; its row, and the time
/// stored.
///
/// # Errors
/// The read or the write failed.
pub fn insert_received(
    conn: &Connection,
    dm: &NewDm<'_>,
) -> rusqlite::Result<(StoredDm, HybridTime)> {
    let time = fitted_time(conn, dm)?;
    let stored = insert_dm(conn, &NewDm { time, ..*dm })?;
    Ok((stored, time))
}
