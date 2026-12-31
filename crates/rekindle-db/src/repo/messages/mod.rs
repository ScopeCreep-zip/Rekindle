//! `messages`: direct messages (plan E2.1) and the delivery state of our
//! own sent messages (plan D1, C7.14), which the outbox's rows project
//! (`repo::outbox`, plan E2.5); channel messages are [`channel`] (E3.1 E2).

pub mod attachments;
pub mod channel;
pub mod channel_admission;

pub mod channel_changes;

use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::{HybridTime, TimeScope};
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::ConversationContext;
use rusqlite::{params, Connection};

use crate::repo::chain_entries::sql_seq;

/// A message's delivery state, if it exists.
///
/// # Errors
/// The query failed or the stored state is not in the vocabulary.
pub fn send_state(
    conn: &Connection,
    owner_key: &str,
    message_id: &str,
) -> rusqlite::Result<Option<SendState>> {
    use rusqlite::OptionalExtension as _;
    conn.query_row(
        "SELECT send_state FROM messages WHERE owner_key = ?1 AND message_id = ?2",
        params![owner_key, message_id],
        |row| {
            let stored: String = row.get(0)?;
            SendState::parse(&stored).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    format!("unknown send state {stored}").into(),
                )
            })
        },
    )
    .optional()
}

/// A direct message, as a chat window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmRow {
    pub id: i64,
    /// The client id its author minted (plan E2.3).
    pub message_id: Option<String>,
    pub peer_key: String,
    pub sender_key: String,
    pub body: String,
    pub time: HybridTime,
    /// Its place in its sender's stream; `None` for a local row.
    pub stream_place: Option<StreamPlace>,
    pub is_read: bool,
    pub send_state: SendState,
    /// A history-gap marker's last retired seq (plan E2.5, D23); `None`
    /// for a message.
    pub history_gap_through: Option<u64>,
    /// Its disappearing timer and deadline (plan E7.1).
    pub expire_seconds: u32,
    pub expire_at: Option<i64>,
    /// A timer-change notice's new timer (plan E7.1); `None` for a message.
    pub timer_notice_seconds: Option<u32>,
    /// The parent's client id when it is a reply, as its frame carried it,
    /// whether or not the parent is held.
    pub reply_to: Option<String>,
}

impl DmRow {
    /// Where it stands in its conversation.
    #[must_use]
    pub fn place(&self) -> HistoryPlace {
        HistoryPlace::of(self.time, &self.sender_key, self.stream_place, self.id)
    }
}

/// A direct message to store (plan E2.3): `message_id` is its client id,
/// minted by its author, and `reply_to` the parent's.
#[derive(Debug, Clone, Copy)]
pub struct NewDm<'a> {
    pub owner_key: &'a str,
    /// The conversation: the peer, or a group's id (32 hex, plan E2.6).
    pub peer_key: &'a str,
    /// `Dm`, or `GroupDm` for a group's message.
    pub conversation_type: rekindle_types::message::ConversationType,
    pub sender_key: &'a str,
    pub body: &'a str,
    /// Its place in the conversation, from the node's time authority.
    pub time: HybridTime,
    pub message_id: &'a str,
    /// The parent's client id, stored as carried (`reply_to_client_id`)
    /// and resolved to the parent's row (`reply_to_id`, `NULL` when the
    /// parent is not held).
    pub reply_to: Option<&'a str>,
    /// Ours is `queued` until the send's outcome (`sent` or `failed`)
    /// replaces it; a received one is `delivered` (plan audit D-3).
    pub send_state: SendState,
    /// Its place in its sender's stream (ours: our outbox's; received: the
    /// one the sender signed), which a `ReadUpTo` names.
    pub stream_place: Option<StreamPlace>,
    /// The timer it carried (plan E7.1; 0 = none) and, for our own copy,
    /// when it is deleted (sent + timer); a received one's starts at its
    /// first display (`repo::disappearing::start_on_display`).
    pub expire_seconds: u32,
    pub expire_at: Option<i64>,
}

/// A stored direct message: its row, and whether this call stored it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredDm {
    pub id: i64,
    /// `false` when its client id was already held (a replay of an
    /// applied message, D24): nothing was written.
    pub inserted: bool,
}

/// Store a direct message. A message whose client id is already held from
/// the same sender is not stored again: the held row is returned, not
/// inserted. Messages are told apart by `(sender, client id)`, never by
/// time, so two in one millisecond are both stored, and a peer reusing
/// our client id stores a row of its own. A reply points at the first
/// held row with the parent's client id. The conversation's time floor is
/// raised with it, both or neither: in the caller's transaction, or in one of
/// its own.
///
/// # Errors
/// The write failed, or `dm` is a channel's (those are [`channel::insert`]'s).
pub fn insert_dm(conn: &Connection, dm: &NewDm<'_>) -> rusqlite::Result<StoredDm> {
    super::friends::atomically(conn, |conn| insert_with_floor(conn, dm))
}

fn insert_with_floor(tx: &Connection, dm: &NewDm<'_>) -> rusqlite::Result<StoredDm> {
    let conversation =
        ConversationContext::of(dm.peer_key, dm.conversation_type).ok_or_else(|| {
            rusqlite::Error::ToSqlConversionFailure("a channel message is not a direct one".into())
        })?;
    let inserted = tx.execute(
        "INSERT INTO messages (owner_key, conversation_id, conversation_type, sender_key, body, \
         timestamp, tick, message_id, reply_to_id, reply_to_client_id, send_state, \
         stream_seq, expire_seconds, expire_at, stream_epoch) \
         VALUES (?1, ?2, ?10, ?3, ?4, ?5, ?13, ?6, \
                 (SELECT id FROM messages WHERE owner_key = ?1 AND conversation_id = ?2 \
                  AND message_id = ?7 ORDER BY id LIMIT 1), ?7, ?8, ?9, ?11, ?12, ?14) \
         ON CONFLICT(owner_key, conversation_id, sender_key, message_id) \
         WHERE message_id IS NOT NULL DO NOTHING",
        params![
            dm.owner_key,
            dm.peer_key,
            dm.sender_key,
            dm.body,
            sql_seq(dm.time.wall_ms)?,
            dm.message_id,
            dm.reply_to,
            dm.send_state.as_str(),
            seq_column(dm.stream_place)?,
            dm.conversation_type.as_str(),
            dm.expire_seconds,
            dm.expire_at,
            dm.time.tick,
            epoch_column(dm.stream_place)?
        ],
    )? > 0;
    if inserted {
        super::time_floors::raise(tx, dm.owner_key, &TimeScope::from(&conversation), dm.time)?;
    }
    let id = tx.query_row(
        "SELECT id FROM messages WHERE owner_key = ?1 AND conversation_id = ?2 \
         AND sender_key = ?3 AND message_id = ?4",
        params![dm.owner_key, dm.peer_key, dm.sender_key, dm.message_id],
        |row| row.get(0),
    )?;
    Ok(StoredDm { id, inserted })
}

fn dm_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DmRow> {
    let stored: String = row.get(6)?;
    Ok(DmRow {
        id: row.get(0)?,
        peer_key: row.get(1)?,
        sender_key: row.get(2)?,
        body: row.get(3)?,
        time: time_of(row)?,
        is_read: row.get(5)?,
        message_id: row.get(7)?,
        send_state: SendState::parse(&stored).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                6,
                rusqlite::types::Type::Text,
                format!("unknown send state {stored}").into(),
            )
        })?,
        stream_place: place_of(row)?,
        history_gap_through: seq_of(row, "history_gap_through")?,
        expire_seconds: row.get(9)?,
        expire_at: row.get(10)?,
        timer_notice_seconds: row.get(11)?,
        reply_to: row.get(12)?,
    })
}

/// The columns of a [`DmRow`], from the table under its own name. Whether it
/// was read is what the conversation's read position says
/// (`repo::read_positions`); our own messages and local rows always are.
const DM_COLS: &str = "id, conversation_id, sender_key, body, timestamp, \
     (sender_key = owner_key OR stream_seq IS NULL OR EXISTS ( \
        SELECT 1 FROM read_positions p JOIN read_runs r ON r.position_id = p.id \
        WHERE p.owner_key = messages.owner_key AND p.kind = messages.conversation_type \
        AND p.conversation_id = messages.conversation_id AND p.community_id IS NULL \
        AND r.author = messages.sender_key AND r.stream_epoch = messages.stream_epoch \
        AND messages.stream_seq BETWEEN r.first_seq AND r.last_seq)) AS is_read, \
     send_state, message_id, history_gap_through, expire_seconds, expire_at, \
     timer_notice_seconds, reply_to_client_id, tick, stream_seq, stream_epoch";

/// The one order of every conversation, newest first: the `HybridTime` its
/// writer signed, then the sender, then the place in the sender's stream, so
/// every member lists the conversation alike whatever order it arrived in. The
/// row id settles only local rows, which have no place.
pub(crate) const HISTORY_ORDER: &str = "timestamp DESC, tick DESC, sender_key DESC, \
     stream_epoch DESC, stream_seq DESC, id DESC";

/// The place in a row's `stream_epoch` and `stream_seq` columns, which are
/// both `NULL` or neither.
pub(crate) fn place_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<StreamPlace>> {
    let epoch = row.as_ref().column_index("stream_epoch")?;
    let epoch = super::time_floors::epoch_at(row, epoch)?;
    Ok(epoch
        .zip(seq_of(row, "stream_seq")?)
        .map(|(epoch, seq)| StreamPlace { epoch, seq }))
}

/// `place` as the `stream_seq` column holds it.
pub(crate) fn seq_column(place: Option<StreamPlace>) -> rusqlite::Result<Option<i64>> {
    place.map(|p| sql_seq(p.seq)).transpose()
}

/// `place` as the `stream_epoch` column holds it.
pub(crate) fn epoch_column(place: Option<StreamPlace>) -> rusqlite::Result<Option<i64>> {
    place.map(|p| sql_seq(p.epoch.get())).transpose()
}

/// A nullable stream or chain number.
pub(crate) fn seq_of(row: &rusqlite::Row<'_>, column: &str) -> rusqlite::Result<Option<u64>> {
    let index = row.as_ref().column_index(column)?;
    row.get::<_, Option<i64>>(index)?
        .map(|_| crate::row::get_u64(row, index))
        .transpose()
}

/// The time in a row's `timestamp` and `tick` columns.
pub(crate) fn time_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<HybridTime> {
    let wall = row.as_ref().column_index("timestamp")?;
    Ok(HybridTime {
        wall_ms: crate::row::get_u64(row, wall)?,
        tick: crate::row::get(row, "tick")?,
    })
}

/// The condition that a row stands before a place, in the terms of
/// [`HISTORY_ORDER`], true when no place is given. It takes six parameters,
/// from `?first`: a [`BoundPlace`]'s. `sender` and `row` are the columns that
/// hold the author and the local row.
pub(crate) fn stands_before(first: usize, sender: &str, row: &str) -> String {
    let [wall, tick, author, epoch, seq, id] = std::array::from_fn(|at| first + at);
    // `NULL` sorts below every number, as `None` does; `-1` stands for it
    // because comparing with `NULL` answers nothing. The first condition is
    // implied by the second and lets the index bound the scan.
    format!(
        "(?{wall} IS NULL OR (timestamp <= ?{wall} \
         AND (timestamp, tick, {sender}, COALESCE(stream_epoch, -1), \
              COALESCE(stream_seq, -1), {row}) \
             < (?{wall}, ?{tick}, ?{author}, ?{epoch}, ?{seq}, ?{id})))"
    )
}

/// A place as [`stands_before`]'s parameters, all `NULL` for no place.
pub(crate) struct BoundPlace<'a> {
    pub wall: Option<i64>,
    pub tick: Option<u32>,
    pub author: Option<&'a str>,
    pub epoch: Option<i64>,
    pub seq: Option<i64>,
    pub row: Option<i64>,
}

impl<'a> BoundPlace<'a> {
    /// # Errors
    /// A number of the place does not fit a column.
    pub(crate) fn of(place: Option<&'a HistoryPlace>) -> rusqlite::Result<Self> {
        Ok(Self {
            wall: place.map(|p| sql_seq(p.time.wall_ms)).transpose()?,
            tick: place.map(|p| p.time.tick),
            author: place.map(|p| p.author.as_str()),
            epoch: place
                .map(|p| epoch_column(p.stream_place).map(|e| e.unwrap_or(-1)))
                .transpose()?,
            seq: place
                .map(|p| seq_column(p.stream_place).map(|s| s.unwrap_or(-1)))
                .transpose()?,
            row: place.map(|p| p.row),
        })
    }
}

/// The newest `limit` messages of `conversation` before `before` (all when
/// `None`), oldest first, in [`HISTORY_ORDER`].
///
/// # Errors
/// The query failed.
pub fn direct_history(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationContext,
    limit: u32,
    before: Option<&HistoryPlace>,
) -> rusqlite::Result<Vec<DmRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {DM_COLS} FROM messages WHERE owner_key = ?1 AND conversation_id = ?2 \
         AND conversation_type = ?3 AND {} ORDER BY {HISTORY_ORDER} LIMIT ?4",
        stands_before(5, "sender_key", "id")
    ))?;
    let place = BoundPlace::of(before)?;
    let mut rows = stmt
        .query_map(
            params![
                owner_key,
                conversation.id(),
                conversation.kind().as_str(),
                limit,
                place.wall,
                place.tick,
                place.author,
                place.epoch,
                place.seq,
                place.row
            ],
            dm_row,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.reverse();
    Ok(rows)
}

/// Our own message whose client id is `message_id` in a conversation of
/// `kind` (a DM or a group DM); `None` when we sent none with that id.
///
/// # Errors
/// The query failed.
pub fn own_message(
    conn: &Connection,
    owner_key: &str,
    kind: rekindle_types::message::ConversationType,
    message_id: &str,
) -> rusqlite::Result<Option<DmRow>> {
    use rusqlite::OptionalExtension as _;
    conn.query_row(
        &format!(
            "SELECT {DM_COLS} FROM messages WHERE owner_key = ?1 AND sender_key = ?1 \
             AND message_id = ?2 AND conversation_type = ?3"
        ),
        params![owner_key, message_id, kind.as_str()],
        dm_row,
    )
    .optional()
}

/// The latest message of each direct conversation, or of the one with `peer`,
/// newest first, at most `limit`.
///
/// # Errors
/// The query failed.
pub fn dm_inbox(
    conn: &Connection,
    owner_key: &str,
    peer: Option<&str>,
    limit: u32,
) -> rusqlite::Result<Vec<DmRow>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {DM_COLS} FROM messages WHERE owner_key = ?1 AND conversation_type = 'dm' \
         AND (?3 IS NULL OR conversation_id = ?3) \
         AND id = (SELECT id FROM messages n WHERE n.owner_key = messages.owner_key \
                   AND n.conversation_id = messages.conversation_id AND n.conversation_type = 'dm' \
                   AND n.history_gap_through IS NULL AND n.timer_notice_seconds IS NULL \
                   ORDER BY {HISTORY_ORDER} LIMIT 1) \
         ORDER BY {HISTORY_ORDER} LIMIT ?2"
    ))?;
    let rows = stmt
        .query_map(params![owner_key, limit, peer], dm_row)?
        .collect();
    rows
}

/// The conversation a message of ours or a peer's belongs to, named by its
/// client id: `(conversation id, type)` of the first row holding it.
///
/// # Errors
/// The query failed or the stored type is not in the vocabulary.
pub fn conversation_of(
    conn: &Connection,
    owner_key: &str,
    message_id: &str,
) -> rusqlite::Result<Option<(String, rekindle_types::message::ConversationType)>> {
    use rusqlite::OptionalExtension as _;
    conn.query_row(
        "SELECT conversation_id, conversation_type FROM messages \
         WHERE owner_key = ?1 AND message_id = ?2 ORDER BY id LIMIT 1",
        params![owner_key, message_id],
        |row| {
            Ok((
                crate::row::get(row, "conversation_id")?,
                crate::row::get_enum(row, "conversation_type")?,
            ))
        },
    )
    .optional()
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
