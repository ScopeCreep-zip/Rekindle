//! What is unread, counted from the messages no run of the position holds.
//! Nothing here is stored, so a count cannot disagree with the messages.

use rekindle_types::attention::Unread;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::subscription_events::ConversationRef;
use rusqlite::{params, Connection, OptionalExtension as _};

use super::{conversation_in, place_of, sql_seq, Key, Source};

/// What is unread in `conversation`. Each message counts once, under its
/// highest rank; our own never count, whichever device wrote them.
///
/// # Errors
/// The query failed.
pub fn unread(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
) -> rusqlite::Result<Unread> {
    let key = Key::of(conversation);
    let source = Source::of(&key);
    let sql = format!(
        "SELECT COUNT(*), COALESCE(SUM(mentions_me), 0) {}",
        source.unseen()
    );
    let (all, mentions): (u32, u32) = conn.prepare_cached(&sql)?.query_row(
        params![
            owner_key,
            key.id,
            Source::third(&key),
            key.ourselves(conn, owner_key)?,
            key.position(conn, owner_key)?
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let rest = all.saturating_sub(mentions);
    let (messages, direct) = match conversation {
        ConversationRef::Channel { .. } | ConversationRef::Thread { .. } => (rest, 0),
        ConversationRef::Dm { .. } | ConversationRef::GroupDm { .. } => (0, rest),
    };
    Ok(Unread {
        messages,
        direct,
        mentions,
    })
}

/// The newest of `peer`'s messages with nothing unread before it in their
/// stream; `None` when their first is unread.
///
/// # Errors
/// The query failed.
pub fn read_through(
    conn: &Connection,
    owner_key: &str,
    peer: &str,
) -> rusqlite::Result<Option<StreamPlace>> {
    let dm = ConversationRef::dm(peer);
    let key = Key::of(&dm);
    let source = Source::of(&key);
    let (table, held) = (source.table, source.rows);
    let first_unread = conn
        .query_row(
            &format!(
                "SELECT stream_epoch, stream_seq {} ORDER BY stream_epoch, stream_seq LIMIT 1",
                source.unseen()
            ),
            params![
                owner_key,
                key.id,
                Source::third(&key),
                key.ourselves(conn, owner_key)?,
                key.position(conn, owner_key)?
            ],
            place_of,
        )
        .optional()?
        .flatten();
    let before = first_unread
        .map(|at| Ok::<_, rusqlite::Error>((sql_seq(at.epoch.get())?, sql_seq(at.seq)?)))
        .transpose()?;
    conn.query_row(
        &format!(
            "SELECT stream_epoch, stream_seq FROM {table} WHERE {held} AND sender_key = ?2 \
             AND (?4 IS NULL OR (stream_epoch, stream_seq) < (?4, ?5)) \
             ORDER BY stream_epoch DESC, stream_seq DESC LIMIT 1"
        ),
        params![
            owner_key,
            key.id,
            Source::third(&key),
            before.map(|(epoch, _)| epoch),
            before.map(|(_, seq)| seq)
        ],
        place_of,
    )
    .optional()
    .map(Option::flatten)
}

/// Every conversation with something unread, and how much: the channels, the
/// threads followed, the DMs and the groups.
///
/// # Errors
/// The query failed.
pub fn waiting(
    conn: &Connection,
    owner_key: &str,
) -> rusqlite::Result<Vec<(ConversationRef, Unread)>> {
    let conversations = conn
        .prepare(
            "SELECT 'channel' AS kind, id AS conversation_id, community_id \
             FROM channels WHERE owner_key = ?1 \
             UNION ALL SELECT 'thread', thread_id, community_id \
             FROM followed_threads WHERE owner_key = ?1 AND following = 1 \
             UNION ALL SELECT 'dm', public_key, NULL FROM friends WHERE owner_key = ?1 \
             UNION ALL SELECT 'group_dm', group_id, NULL FROM group_dms WHERE owner_key = ?1",
        )?
        .query_map([owner_key], conversation_in)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut waiting = Vec::new();
    for conversation in conversations {
        let unread = unread(conn, owner_key, &conversation)?;
        if unread != Unread::default() {
            waiting.push((conversation, unread));
        }
    }
    Ok(waiting)
}
