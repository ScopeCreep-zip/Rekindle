//! History-gap markers (plan E2.5 D23; groups E2.6): the local row a
//! conversation shows where a writer's chain was retired before we read it.

use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::{HybridTime, TimeScope};
use rusqlite::{params, Connection};

use super::chain_entries::sql_seq;

/// Store the local marker of a history gap (plan E2.5, D23; groups E2.6):
/// `writer`'s chain entries through `through_seq` were retired before we
/// fetched them. For a DM the conversation is the peer and the writer the
/// peer; for a group the conversation is the group's id and the writer the
/// member whose chain retired. It is never sent: an empty body from the
/// writer, `delivered` and never unread, at the time the node gave it in `scope`,
/// whose floor is raised with it. A second marker for the same
/// `(conversation, writer, through_seq)` is not stored. The place of the row
/// held, whichever it is, is returned.
///
/// # Errors
/// `through_seq` is not a stored seq (0 or above `i64::MAX`), or the write
/// failed.
pub fn insert(
    conn: &Connection,
    owner_key: &str,
    conversation: (&str, rekindle_types::message::ConversationType),
    writer: &str,
    through_seq: u64,
    (scope, time): (&TimeScope, HybridTime),
) -> rusqlite::Result<HistoryPlace> {
    let (through, wall_ms) = (sql_seq(through_seq)?, sql_seq(time.wall_ms)?);
    let (conversation_id, kind) = (conversation.0, conversation.1.as_str());
    super::friends::atomically(conn, |conn| {
        let stored = conn.execute(
            "INSERT INTO messages (owner_key, conversation_id, conversation_type, sender_key, \
             body, timestamp, tick, send_state, history_gap_through) \
             SELECT ?1, ?2, ?3, ?4, '', ?5, ?7, 'delivered', ?6 \
             WHERE NOT EXISTS (SELECT 1 FROM messages WHERE owner_key = ?1 \
                               AND conversation_id = ?2 AND conversation_type = ?3 \
                               AND sender_key = ?4 AND history_gap_through = ?6)",
            params![
                owner_key,
                conversation_id,
                kind,
                writer,
                wall_ms,
                through,
                time.tick
            ],
        )?;
        if stored > 0 {
            super::time_floors::raise(conn, owner_key, scope, time)?;
        }
        conn.query_row(
            "SELECT id, timestamp, tick FROM messages WHERE owner_key = ?1 \
             AND conversation_id = ?2 AND conversation_type = ?3 AND sender_key = ?4 \
             AND history_gap_through = ?5",
            params![owner_key, conversation_id, kind, writer, through],
            |row| {
                let time = super::messages::time_of(row)?;
                Ok(HistoryPlace::of(time, writer, None, row.get(0)?))
            },
        )
    })
}

/// Remove `writer`'s gap markers of `kind` conversations through
/// `reached` (plan E3.3, D23): a later read reached the head they marked,
/// so the entries they stood for are in the history now. Returns how many
/// were removed.
///
/// # Errors
/// `reached` is not a stored seq (above `i64::MAX`), or the write failed.
pub fn close(
    conn: &Connection,
    owner_key: &str,
    kind: rekindle_types::message::ConversationType,
    writer: &str,
    reached: u64,
) -> rusqlite::Result<usize> {
    let reached =
        i64::try_from(reached).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
    conn.execute(
        "DELETE FROM messages WHERE owner_key = ?1 AND conversation_type = ?2 \
         AND sender_key = ?3 AND history_gap_through IS NOT NULL \
         AND history_gap_through <= ?4",
        params![owner_key, kind.as_str(), writer, reached],
    )
}

/// Whether `writer`'s stored messages of `conversation` hold every number
/// strictly between `after` (the place at our cursor, `None` while there is
/// none) and `next` (the first entry's after a retire mark), plan E2.6 G4: a
/// retired stretch whose every entry came as a hint is no gap of ours. Only
/// stored rows count, never the numbers alone (a hidden real gap is worse than
/// a false one): a `next` at or below `after` holds nothing, and neither does
/// one of another epoch, since nothing says where the earlier epoch ended.
///
/// # Errors
/// A number does not fit a row, or the query failed.
pub fn stretch_held(
    conn: &Connection,
    owner_key: &str,
    conversation: (&str, rekindle_types::message::ConversationType),
    writer: &str,
    (after, next): (Option<StreamPlace>, StreamPlace),
) -> rusqlite::Result<bool> {
    if after.is_some_and(|after| after.epoch != next.epoch) {
        return Ok(false);
    }
    let after = after.map_or(0, |after| after.seq);
    let Some(between) = (next.seq).checked_sub(after).and_then(|d| d.checked_sub(1)) else {
        return Ok(false);
    };
    let held: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT stream_seq) FROM messages WHERE owner_key = ?1 \
         AND conversation_id = ?2 AND conversation_type = ?3 AND sender_key = ?4 \
         AND history_gap_through IS NULL AND stream_epoch = ?7 \
         AND stream_seq > ?5 AND stream_seq < ?6",
        params![
            owner_key,
            conversation.0,
            conversation.1.as_str(),
            writer,
            sql_seq(after)?,
            sql_seq(next.seq)?,
            sql_seq(next.epoch.get())?
        ],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(held).is_ok_and(|h| h == between))
}
