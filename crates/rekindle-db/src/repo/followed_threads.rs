//! `followed_threads`: which threads the user follows. How far each is read is
//! its position in `read_positions`, and its unread count is counted there.

use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;
use rusqlite::{params, Connection, OptionalExtension as _};

use super::chain_entries::sql_seq;
use super::conversation_key::Key;
use super::messages::{place_of, stands_before, time_of, BoundPlace, HISTORY_ORDER};
use super::threads::ThreadMessageRow;

/// Why a thread is followed or not from now on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The user followed it or replied in it, or was mentioned in it.
    Follow,
    /// The user stopped following it.
    Unfollow,
    /// It concerns the user: they began it, or its first message is theirs.
    /// It never undoes what was decided before.
    Concerned,
}

/// Decide about `thread` of `community` at `now_ms`. Whether that changed it.
///
/// # Errors
/// The community is not held here, or the write failed.
pub fn decide(
    conn: &Connection,
    owner_key: &str,
    (community, thread): (&str, &str),
    decision: Decision,
    now_ms: u64,
) -> rusqlite::Result<bool> {
    let (following, own_choice) = match decision {
        Decision::Follow => (true, true),
        Decision::Unfollow => (false, true),
        Decision::Concerned => (true, false),
    };
    let changed = conn.execute(
        "INSERT INTO followed_threads (owner_key, community_id, thread_id, following, decided_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (owner_key, community_id, thread_id) DO UPDATE \
         SET following = excluded.following, decided_at = excluded.decided_at \
         WHERE ?6 AND following != excluded.following",
        params![
            owner_key,
            community,
            thread,
            following,
            sql_seq(now_ms)?,
            own_choice
        ],
    )?;
    Ok(changed > 0)
}

/// Decide about the thread of a reply just stored, in its transaction. Our
/// own reply and one that mentions us follow it, whatever was decided before;
/// any other follows a thread that concerns us and was never decided about.
pub(super) fn on_reply(
    conn: &Connection,
    owner_key: &str,
    community: &str,
    reply: &ThreadMessageRow<'_>,
) -> rusqlite::Result<bool> {
    let thread = ConversationRef::thread(community, reply.thread_id);
    let ourselves = Key::of(&thread).ourselves(conn, owner_key)?;
    let decision = if reply.mentions_me || ourselves.as_deref() == Some(reply.sender_pseudonym) {
        Decision::Follow
    } else if reply.concerns_me {
        Decision::Concerned
    } else {
        return Ok(false);
    };
    decide(
        conn,
        owner_key,
        (community, reply.thread_id),
        decision,
        reply.time.wall_ms,
    )
}

/// Whether the user follows `thread` of `community`.
///
/// # Errors
/// The query failed.
pub fn is_followed(
    conn: &Connection,
    owner_key: &str,
    community: &str,
    thread: &str,
) -> rusqlite::Result<bool> {
    let following = conn
        .prepare_cached(
            "SELECT following FROM followed_threads \
             WHERE owner_key = ?1 AND community_id = ?2 AND thread_id = ?3",
        )?
        .query_row(params![owner_key, community, thread], |row| row.get(0))
        .optional()?;
    Ok(following.unwrap_or(false))
}

/// A followed thread and where its last reply stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Followed {
    pub thread: ConversationRef,
    pub last_reply: HistoryPlace,
}

/// The `limit` followed threads whose last reply is newest, only those whose
/// last reply stands before `before` when given, newest first. A thread with
/// no reply held here is not among them.
///
/// # Errors
/// The query failed, or a row is malformed.
pub fn page(
    conn: &Connection,
    owner_key: &str,
    before: Option<&HistoryPlace>,
    limit: u32,
) -> rusqlite::Result<Vec<Followed>> {
    let place = BoundPlace::of(before)?;
    conn.prepare(&format!(
        "WITH replies AS (SELECT *, sender_pseudonym AS sender_key FROM thread_messages) \
         SELECT f.community_id, f.thread_id, r.id, timestamp, tick, sender_key, \
                stream_epoch, stream_seq \
         FROM followed_threads f JOIN replies r ON r.id = ( \
             SELECT id FROM replies n WHERE n.owner_key = f.owner_key \
             AND n.community_id = f.community_id AND n.thread_id = f.thread_id \
             ORDER BY {HISTORY_ORDER} LIMIT 1) \
         WHERE f.owner_key = ?1 AND f.following = 1 AND {} \
         ORDER BY {HISTORY_ORDER} LIMIT ?2",
        stands_before(3, "sender_key", "r.id")
    ))?
    .query_map(
        params![
            owner_key,
            limit,
            place.wall,
            place.tick,
            place.author,
            place.epoch,
            place.seq,
            place.row
        ],
        |row| {
            let author: String = row.get("sender_key")?;
            Ok(Followed {
                thread: ConversationRef::Thread {
                    community: row.get(0)?,
                    thread: row.get(1)?,
                },
                last_reply: HistoryPlace::of(time_of(row)?, author, place_of(row)?, row.get(2)?),
            })
        },
    )?
    .collect()
}

#[cfg(test)]
#[path = "followed_threads_tests.rs"]
mod tests;
