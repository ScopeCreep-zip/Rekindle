//! The replies held in a community's threads. A thread itself is its merged
//! governance entry and has no row.

use rekindle_types::epoch::StreamPlace;
use rekindle_types::hybrid_time::{HybridTime, TimeScope};
use rusqlite::{params, Connection};

use super::chain_entries::sql_seq;

/// A reply received in a thread, identified by its verified author and wire id.
pub struct ThreadMessageRow<'a> {
    pub thread_id: &'a str,
    pub message_id: &'a str,
    pub sender_pseudonym: &'a str,
    pub body: &'a str,
    pub time: HybridTime,
    /// Its place in its author's stream.
    pub stream_place: StreamPlace,
    pub reply_to_id: Option<&'a str>,
    /// It mentions us; never set on our own reply.
    pub mentions_me: bool,
    /// We began its thread, or wrote the message the thread is about.
    pub concerns_me: bool,
}

/// What storing a reply did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredReply {
    /// It was not held here before.
    pub new: bool,
    /// The user follows its thread from this reply on.
    pub now_followed: bool,
}

/// Store `message` once per author and wire id, raise its community's time
/// floor and follow the thread when the reply is a reason to
/// (`repo::followed_threads`), all or nothing.
///
/// # Errors
/// A write failed.
pub fn insert_message(
    conn: &Connection,
    owner_key: &str,
    community_id: &str,
    message: &ThreadMessageRow<'_>,
) -> rusqlite::Result<StoredReply> {
    let tx = conn.unchecked_transaction()?;
    let new = tx.execute(
        "INSERT INTO thread_messages \
         (owner_key, community_id, thread_id, message_id, sender_pseudonym, body, timestamp, tick, \
          stream_epoch, stream_seq, reply_to_id, mentions_me) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
         ON CONFLICT (owner_key, community_id, thread_id, sender_pseudonym, message_id) DO NOTHING",
        params![
            owner_key,
            community_id,
            message.thread_id,
            message.message_id,
            message.sender_pseudonym,
            message.body,
            sql_seq(message.time.wall_ms)?,
            message.time.tick,
            sql_seq(message.stream_place.epoch.get())?,
            sql_seq(message.stream_place.seq)?,
            message.reply_to_id,
            message.mentions_me,
        ],
    )? > 0;
    let mut now_followed = false;
    if new {
        let scope = TimeScope::Community(community_id.to_owned());
        super::time_floors::raise(&tx, owner_key, &scope, message.time)?;
        now_followed = super::followed_threads::on_reply(&tx, owner_key, community_id, message)?;
    }
    tx.commit()?;
    Ok(StoredReply { new, now_followed })
}

/// How many reply rows `thread_id` of `community_id` holds for `owner_key`.
///
/// # Errors
/// The query failed.
pub fn message_rows(
    conn: &Connection,
    owner_key: &str,
    community_id: &str,
    thread_id: &str,
) -> rusqlite::Result<u32> {
    conn.query_row(
        "SELECT COUNT(*) FROM thread_messages \
         WHERE owner_key = ?1 AND community_id = ?2 AND thread_id = ?3",
        params![owner_key, community_id, thread_id],
        |row| row.get(0),
    )
}

#[cfg(test)]
#[path = "threads_tests.rs"]
mod tests;
