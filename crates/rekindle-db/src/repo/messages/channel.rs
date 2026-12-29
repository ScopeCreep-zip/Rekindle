//! Channel messages in `messages` (`conversation_type = 'channel'`), on both
//! hosts (plan E3.1 E2: the desktop's `message_repo` moved here so the
//! daemon stores channel messages too).

use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::{HybridTime, TimeScope};
use rekindle_types::id::ChannelId;
use rekindle_types::message::SendState;
use rekindle_types::presence::HistoryRange;
use rekindle_types::thread::ThreadReplyRef;
use rusqlite::{params, Connection, OptionalExtension, Row};

use super::{
    epoch_column, place_of, seq_column, seq_of, stands_before, time_of, BoundPlace, HISTORY_ORDER,
};
use crate::repo::chain_entries::sql_seq;
use crate::row::{get, get_u64};

/// Full column set for a channel-message row insert. Mirrors the `messages`
/// table shape; grouping the fields keeps the insert under the argument
/// budget while each field stays explicit at the construction site.
#[derive(Clone, Copy)]
pub struct ChannelMessageInsert<'a> {
    pub owner_key: &'a str,
    pub community_id: &'a str,
    pub channel_id: &'a str,
    pub sender_key: &'a str,
    pub body: &'a str,
    /// Its place in the channel, from the node's time authority.
    pub time: HybridTime,
    /// Its place in its author's stream. Our own post's is given to it with its
    /// outbox row (`repo::outbox::enqueue_post`), whatever is set here.
    pub stream_place: Option<StreamPlace>,
    /// Where a received post was read: its author's member record and the
    /// chain seq of the outbox entry that carried it. `None` for our own.
    pub chain: Option<ChainPlace<'a>>,
    pub mek_generation: Option<i64>,
    pub message_id: &'a str,
    pub automod_blurred: bool,
    pub forwarded_from_author: Option<&'a str>,
    /// The thread reply of the same sender that this post repeats.
    pub broadcast_of: Option<&'a ThreadReplyRef>,
    pub flags: u32,
    pub attachment_json: Option<&'a str>,
    /// `Delivered` for a received row; our own post's state otherwise
    /// (plan D1).
    pub send_state: SendState,
    /// The message id of the message this one replies to; stored as its
    /// local row (`reply_to_id`) when we hold that parent.
    pub reply_to: Option<&'a str>,
    /// A received message that mentions us (plan E3.1, D25), from
    /// `rekindle_channel::mentions`; never set on our own post.
    pub mentions_me: bool,
}

/// The entry of an author's channel outbox (`M`/4) a post was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainPlace<'a> {
    /// The author's member record, whose subkey 4 heads the chain.
    pub record: &'a str,
    /// The entry's seq in that chain.
    pub seq: u64,
}

/// One post of a channel, as every path that acts on a stored one names
/// it: its channel and its message id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostKey {
    pub channel: String,
    pub message: String,
}

/// Drop every post of `sender` that was read from `record`'s chain above
/// seq `head` (0: every post read from it): each is tombstoned as its
/// author's own delete is, its body and attachment record purged, at
/// `dropped_at` (seconds). A departure's head is a seq of that chain, and
/// no reader keeps a departed author's post past it, whichever of the
/// author's outbox and the departure this reader happened to read first.
/// The rows dropped, in channel then message order; a second call drops
/// nothing.
///
/// # Errors
/// A number does not fit a row, or the write failed.
pub fn drop_past_head(
    conn: &Connection,
    owner_key: &str,
    sender: &str,
    record: &str,
    head: u64,
    dropped_at: u64,
) -> rusqlite::Result<Vec<PostKey>> {
    let head =
        i64::try_from(head).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    let mut stmt = conn.prepare(
        "UPDATE messages SET body = '', edited_at = NULL, attachment_json = NULL, deleted_at = ?5 \
         WHERE owner_key = ?1 AND conversation_type = 'channel' AND sender_key = ?2 COLLATE NOCASE \
           AND chain_record = ?3 AND chain_seq > ?4 AND deleted_at IS NULL AND message_id IS NOT NULL \
         RETURNING conversation_id, message_id",
    )?;
    let rows = stmt.query_map(
        params![
            owner_key,
            sender,
            record,
            head,
            i64::try_from(dropped_at).unwrap_or(i64::MAX)
        ],
        |row| {
            Ok(PostKey {
                channel: row.get(0)?,
                message: row.get(1)?,
            })
        },
    )?;
    let mut dropped = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    dropped.sort_by(|a, b| (&a.channel, &a.message).cmp(&(&b.channel, &b.message)));
    Ok(dropped)
}

/// Insert one channel message row and raise its community's time floor, both
/// or neither: in the caller's transaction, or in one of its own. The row's id.
///
/// # Errors
/// Its time or number does not fit a row, or the insert failed.
pub fn insert(conn: &Connection, msg: &ChannelMessageInsert<'_>) -> rusqlite::Result<i64> {
    crate::repo::friends::atomically(conn, |conn| insert_with_floor(conn, msg))
}

fn insert_with_floor(tx: &Connection, msg: &ChannelMessageInsert<'_>) -> rusqlite::Result<i64> {
    let reply_to_id = match msg.reply_to {
        Some(parent) => row_id_by_message_id(tx, msg.owner_key, msg.channel_id, parent)?,
        None => None,
    };
    tx.execute(
        "INSERT INTO messages \
         (owner_key, conversation_id, conversation_type, sender_key, body, automod_blurred, timestamp, tick, \
          mek_generation, message_id, stream_epoch, stream_seq, forwarded_from_author, flags, \
          attachment_json, send_state, reply_to_id, mentions_me, broadcast_thread, broadcast_reply, \
          chain_record, chain_seq) \
         VALUES (?, ?, 'channel', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            msg.owner_key,
            msg.channel_id,
            msg.sender_key,
            msg.body,
            i32::from(msg.automod_blurred),
            sql_seq(msg.time.wall_ms)?,
            msg.time.tick,
            msg.mek_generation,
            msg.message_id,
            epoch_column(msg.stream_place)?,
            seq_column(msg.stream_place)?,
            msg.forwarded_from_author,
            i64::from(msg.flags),
            msg.attachment_json,
            msg.send_state.as_str(),
            reply_to_id,
            i32::from(msg.mentions_me),
            msg.broadcast_of.map(|reply| &reply.thread_id),
            msg.broadcast_of.map(|reply| &reply.message_id),
            msg.chain.map(|chain| chain.record),
            msg.chain.map(|chain| sql_seq(chain.seq)).transpose()?,
        ],
    )?;
    let id = tx.last_insert_rowid();
    let scope = TimeScope::Community(msg.community_id.to_owned());
    crate::repo::time_floors::raise(tx, msg.owner_key, &scope, msg.time)?;
    Ok(id)
}

/// Mark the stored channel message `message_id` as unreadable for
/// `reason` (`UndecryptableReason::as_str`): its body stays empty.
///
/// # Errors
/// The update failed.
pub fn mark_undecryptable(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    message_id: &str,
    reason: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET undecryptable_reason = ?4 \
         WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel' \
           AND message_id = ?3",
        params![owner_key, channel_id, message_id, reason],
    )?;
    Ok(())
}

/// The local row id of the channel message `message_id`, when we hold it.
///
/// # Errors
/// The query failed.
pub fn row_id_by_message_id(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    message_id: &str,
) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT id FROM messages \
         WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel' \
           AND message_id = ?3 LIMIT 1",
        params![owner_key, channel_id, message_id],
        |row| row.get(0),
    )
    .optional()
}

/// What we hold of a channel message a record read returns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldMessage {
    /// Stored and shown; `blurred` when the gate hid it.
    Shown { blurred: bool },
    /// Its author deleted it (plan E3.3 E3): the record's copy is not shown.
    Deleted,
}

/// What we hold of the channel message `message_id`, when we hold it.
///
/// # Errors
/// The query failed.
pub fn held(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    message_id: &str,
) -> rusqlite::Result<Option<HeldMessage>> {
    conn.query_row(
        "SELECT automod_blurred, deleted_at IS NOT NULL FROM messages \
         WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel' \
           AND message_id = ?3 LIMIT 1",
        params![owner_key, channel_id, message_id],
        |row| {
            Ok(if row.get::<_, bool>(1)? {
                HeldMessage::Deleted
            } else {
                HeldMessage::Shown {
                    blurred: row.get::<_, i64>(0)? != 0,
                }
            })
        },
    )
    .optional()
}

/// The timestamp (ms) of `sender_key`'s latest stored post in `channel_id`
/// at or before `at_or_before_ms`, other than the post `message_id` itself
/// (when it has one): the
/// post a received one's slowmode is judged against (plan E3.1 FX2). Every
/// admitted or hidden post is stored and a dropped one is not, so the
/// stored rows are the posts we hold.
///
/// # Errors
/// The query failed.
pub fn latest_by_sender_at_or_before(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    sender_key: &str,
    at_or_before_ms: i64,
    message_id: Option<&str>,
) -> rusqlite::Result<Option<i64>> {
    conn.query_row(
        "SELECT MAX(timestamp) FROM messages \
         WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel' \
           AND sender_key = ?3 AND timestamp <= ?4 \
           AND (?5 IS NULL OR message_id IS NOT ?5)",
        params![
            owner_key,
            channel_id,
            sender_key,
            at_or_before_ms,
            message_id
        ],
        |row| row.get(0),
    )
}

/// The local row (`reply_to_id`) that our stored channel message
/// `message_id` replies to, or `None` when it is not a reply or not stored.
pub fn reply_row_id(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    message_id: &str,
) -> rusqlite::Result<Option<i64>> {
    let row: Option<Option<i64>> = conn
        .query_row(
            "SELECT reply_to_id FROM messages \
             WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel' \
               AND message_id = ?3 LIMIT 1",
            params![owner_key, channel_id, message_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(row.flatten())
}

/// The sender and plaintext of one stored channel message: what a forward
/// re-encrypts (the forwarder never fetches the source from the DHT), and what
/// a thread without a title is called by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardSource {
    pub sender_key: String,
    pub body: String,
    /// An automod rule hides its body here until it is revealed.
    pub automod_blurred: bool,
    /// The message id of the stored parent it replies to.
    pub reply_to: Option<String>,
}

/// Look up a stored channel message by its protocol message id.
///
/// # Errors
/// The query failed.
pub fn find_by_message_id(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    message_id: &str,
) -> rusqlite::Result<Option<ForwardSource>> {
    conn.query_row(
        "SELECT m.sender_key, m.body, p.message_id, m.automod_blurred FROM messages m \
         LEFT JOIN messages p ON p.id = m.reply_to_id \
         WHERE m.owner_key = ?1 AND m.conversation_id = ?2 AND m.conversation_type = 'channel' \
           AND m.message_id = ?3 LIMIT 1",
        params![owner_key, channel_id, message_id],
        |row| {
            Ok(ForwardSource {
                sender_key: row.get(0)?,
                body: row.get(1)?,
                reply_to: row.get(2)?,
                automod_blurred: row.get(3)?,
            })
        },
    )
    .optional()
}

/// What a stored received channel message tells the notification gate:
/// whether it mentions us (the receive pipeline's reader-validated verdict,
/// plan E3.1 D25) and its wire `flags`. `None` when no row has the id.
///
/// # Errors
/// The read failed.
pub fn notify_fields(
    conn: &Connection,
    owner_key: &str,
    message_id: &str,
) -> rusqlite::Result<Option<(bool, u32)>> {
    conn.query_row(
        "SELECT mentions_me, flags FROM messages \
         WHERE owner_key = ?1 AND conversation_type = 'channel' AND message_id = ?2 LIMIT 1",
        params![owner_key, message_id],
        |row| Ok((get::<bool>(row, "mentions_me")?, get::<u32>(row, "flags")?)),
    )
    .optional()
}

/// One stored channel message, read strictly (plan D2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredChannelMessage {
    pub id: i64,
    pub sender_key: String,
    pub body: String,
    pub automod_blurred: bool,
    pub time: HybridTime,
    /// Its place in its sender's stream; `None` for a local row.
    pub stream_place: Option<StreamPlace>,
    pub message_id: Option<String>,
    pub forwarded_from_author: Option<String>,
    /// The thread reply of the same sender that it repeats.
    pub broadcast_of: Option<ThreadReplyRef>,
    pub attachment_json: Option<String>,
    pub flags: u32,
    pub send_state: SendState,
    /// Why our `failed` post was not delivered, as the user reads it.
    pub failure_reason: Option<String>,
    /// When its author last edited it, in seconds (plan E3.3).
    pub edited_at: Option<i64>,
    /// The moderator who removed it (plan E3.3 M4); its body is gone.
    pub removed_by: Option<String>,
    /// A history-gap marker row (plan E3.3, D23): the sender's channel
    /// outbox reaches this chain seq and no read reached it; body empty.
    pub history_gap_through: Option<u64>,
    /// Stored without its body, and why (`mark_undecryptable`).
    pub undecryptable_reason: Option<String>,
    /// The message id of the message it answers, when we held that one.
    pub reply_to: Option<String>,
}

impl StoredChannelMessage {
    /// Where it stands in its channel.
    #[must_use]
    pub fn place(&self) -> HistoryPlace {
        HistoryPlace::of(self.time, &self.sender_key, self.stream_place, self.id)
    }
}

/// Up to `limit` messages of `channel_id`, oldest first; with `before`, only
/// those that stand before it. A message its author deleted is not one; one a moderator removed is, with its
/// body gone and `removed_by` set (plan E3.3 M4). In the one order of every conversation
/// ([`HISTORY_ORDER`]).
///
/// # Errors
/// The query failed or a row is malformed.
pub fn page(
    conn: &Connection,
    owner_key: &str,
    channel_id: &str,
    before: Option<&HistoryPlace>,
    limit: u32,
) -> rusqlite::Result<Vec<StoredChannelMessage>> {
    let mut stmt = conn.prepare(&format!(
        "{VISIBLE_CHANNEL_ROWS} AND {} ORDER BY {HISTORY_ORDER} LIMIT ?3",
        stands_before(4, "sender_key", "id")
    ))?;
    let place = BoundPlace::of(before)?;
    let rows = stmt.query_map(
        params![
            owner_key,
            channel_id,
            limit,
            place.wall,
            place.tick,
            place.author,
            place.epoch,
            place.seq,
            place.row
        ],
        decode_row,
    )?;
    let mut out = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    out.reverse();
    Ok(out)
}

const VISIBLE_CHANNEL_ROWS: &str =
    "SELECT id, sender_key, body, automod_blurred, timestamp, tick, stream_epoch, stream_seq, message_id,
            forwarded_from_author, broadcast_thread, broadcast_reply,
            attachment_json, flags, send_state, failure_reason, edited_at, deleted_by,
            history_gap_through, undecryptable_reason,
            (SELECT parent.message_id FROM messages parent WHERE parent.id = messages.reply_to_id)
                AS reply_to
     FROM messages
     WHERE owner_key = ?1 AND conversation_id = ?2 AND conversation_type = 'channel'
       AND (deleted_at IS NULL OR deleted_by IS NOT NULL)";

/// The visible row for one author's post, independent of pagination.
///
/// # Errors
/// The query failed or the row is malformed.
pub fn visible_post(
    conn: &Connection,
    post: super::channel_admission::Post<'_>,
) -> rusqlite::Result<Option<StoredChannelMessage>> {
    conn.query_row(
        &format!("{VISIBLE_CHANNEL_ROWS} AND sender_key = ?3 AND message_id = ?4"),
        params![post.owner, post.stream, post.sender, post.message],
        decode_row,
    )
    .optional()
}

fn decode_row(row: &Row<'_>) -> rusqlite::Result<StoredChannelMessage> {
    let stored: String = get(row, "send_state")?;
    let send_state = SendState::parse(&stored).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown send state {stored}").into(),
        )
    })?;
    Ok(StoredChannelMessage {
        id: get(row, "id")?,
        sender_key: get(row, "sender_key")?,
        body: get(row, "body")?,
        automod_blurred: get::<i64>(row, "automod_blurred")? != 0,
        time: time_of(row)?,
        stream_place: place_of(row)?,
        message_id: get(row, "message_id")?,
        forwarded_from_author: get(row, "forwarded_from_author")?,
        broadcast_of: get::<Option<String>>(row, "broadcast_thread")?
            .zip(get::<Option<String>>(row, "broadcast_reply")?)
            .map(|(thread_id, message_id)| ThreadReplyRef {
                thread_id,
                message_id,
            }),
        attachment_json: get(row, "attachment_json")?,
        flags: get(row, "flags")?,
        send_state,
        failure_reason: get(row, "failure_reason")?,
        edited_at: get(row, "edited_at")?,
        removed_by: get(row, "deleted_by")?,
        history_gap_through: seq_of(row, "history_gap_through")?,
        undecryptable_reason: get(row, "undecryptable_reason")?,
        reply_to: get(row, "reply_to")?,
    })
}

/// Our post `message_id` of a channel did not reach its readers: it reads
/// `failed` with `reason` (plan E3.2 S9, F9-3; S7l's key deadline). A post
/// still waiting, written, or failed takes it; a received message never
/// (its state is `delivered`). Whether a row changed.
///
/// # Errors
/// The write failed.
pub fn fail_own_post(
    conn: &Connection,
    owner_key: &str,
    message_id: &str,
    reason: &str,
) -> rusqlite::Result<bool> {
    let changed = conn.execute(
        "UPDATE messages SET send_state = 'failed', failure_reason = ?3 \
         WHERE owner_key = ?1 AND message_id = ?2 AND conversation_type = 'channel' \
           AND send_state IN ('awaiting_key', 'queued', 'sent', 'failed')",
        params![owner_key, message_id, reason],
    )?;
    Ok(changed > 0)
}

/// The span of the stored messages of each channel of `community_id`, in wall
/// milliseconds, a channel with no message left out: the ranges our history
/// ad names (`M`/5).
///
/// # Errors
/// The query failed or a row is malformed.
pub fn history_ranges(
    conn: &Connection,
    owner_key: &str,
    community_id: &str,
) -> rusqlite::Result<Vec<HistoryRange>> {
    let mut stmt = conn.prepare(
        "SELECT conversation_id, MIN(timestamp) AS oldest, MAX(timestamp) AS newest \
         FROM messages \
         WHERE owner_key = ?1 AND conversation_type = 'channel' AND history_gap_through IS NULL \
           AND conversation_id IN (SELECT id FROM channels WHERE owner_key = ?1 AND community_id = ?2) \
         GROUP BY conversation_id ORDER BY conversation_id",
    )?;
    let rows = stmt.query_map(params![owner_key, community_id], |row| {
        let channel: String = row.get(0)?;
        Ok(HistoryRange {
            channel_id: ChannelId::from_hex(&channel).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    "not a 16-byte hex channel id".into(),
                )
            })?,
            oldest_ms: get_u64(row, 1)?,
            newest_ms: get_u64(row, 2)?,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
#[path = "channel_tests.rs"]
mod tests;
