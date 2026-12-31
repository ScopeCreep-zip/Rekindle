//! `read_positions` and `read_runs`: which messages of each conversation this
//! identity has seen ([`ReadPosition`]), and what is unread, counted from the
//! messages themselves. One implementation for channels, threads, DMs and
//! groups.

mod counts;

use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::message::ConversationType;
use rekindle_types::read_position::{MessageRef, ReadPosition, Seen, SeenRun};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::thread_reply_id;
use rusqlite::{params, Connection, OptionalExtension as _};

pub use counts::{read_through, unread, waiting};

use super::chain_entries::sql_seq;
use super::conversation_key::{conversation_in, Key};
use super::messages::{place_of, stands_before, time_of, BoundPlace};
use super::time_floors::epoch_at;

impl Key<'_> {
    fn position(&self, conn: &Connection, owner: &str) -> rusqlite::Result<Option<i64>> {
        conn.query_row(
            "SELECT id FROM read_positions WHERE owner_key = ?1 AND kind = ?2 \
             AND conversation_id = ?3 AND community_id IS ?4",
            params![owner, self.kind, self.id, self.community],
            |row| row.get(0),
        )
        .optional()
    }

    /// Whether the row it belongs to is held here: its community, its friend
    /// or its group.
    fn is_held(&self, conn: &Connection, owner: &str) -> rusqlite::Result<bool> {
        let (sql, id) = match (self.kind, self.community) {
            (_, Some(community)) => (
                "SELECT EXISTS (SELECT 1 FROM communities WHERE owner_key = ?1 AND id = ?2)",
                community,
            ),
            ("dm", None) => (
                "SELECT EXISTS (SELECT 1 FROM friends WHERE owner_key = ?1 AND public_key = ?2)",
                self.id,
            ),
            (_, None) => (
                "SELECT EXISTS (SELECT 1 FROM group_dms WHERE owner_key = ?1 AND group_id = ?2)",
                self.id,
            ),
        };
        conn.query_row(sql, params![owner, id], |row| row.get(0))
    }
}

/// Where a kind of conversation keeps its messages.
struct Source {
    table: &'static str,
    author: &'static str,
    /// Which rows are its messages: `?1` the owner, `?2` the conversation,
    /// `?3` [`Self::third`]. Not a gap marker or a timer notice, and not one
    /// that was deleted.
    rows: &'static str,
}

impl Source {
    fn of(key: &Key<'_>) -> Self {
        if key.kind == "thread" {
            Self {
                table: "thread_messages",
                author: "sender_pseudonym",
                rows: "owner_key = ?1 AND thread_id = ?2 AND community_id = ?3",
            }
        } else {
            Self {
                table: "messages",
                author: "sender_key",
                rows: "owner_key = ?1 AND conversation_id = ?2 AND conversation_type = ?3 \
                       AND stream_seq IS NOT NULL AND history_gap_through IS NULL \
                       AND timer_notice_seconds IS NULL AND deleted_at IS NULL",
            }
        }
    }

    fn third<'a>(key: &Key<'a>) -> &'a str {
        match (key.kind, key.community) {
            ("thread", Some(community)) => community,
            _ => key.kind,
        }
    }

    /// Where `message` stands; `None` when it is not held here.
    fn place(
        &self,
        conn: &Connection,
        owner: &str,
        key: &Key<'_>,
        message: &MessageRef,
    ) -> rusqlite::Result<Option<HistoryPlace>> {
        // A thread's replies are shown under a key that holds the author too.
        let stored_id = match key.kind {
            "thread" => thread_reply_id(&message.author, &message.message_id),
            _ => Some(message.message_id.as_str()),
        };
        let Some(stored_id) = stored_id else {
            return Ok(None);
        };
        let Self {
            table,
            author,
            rows,
        } = self;
        conn.prepare_cached(&format!(
            "SELECT id, timestamp, tick, stream_epoch, stream_seq FROM {table} \
             WHERE {rows} AND {author} = ?4 AND message_id = ?5"
        ))?
        .query_row(
            params![owner, key.id, Self::third(key), message.author, stored_id],
            |row| {
                Ok(HistoryPlace::of(
                    time_of(row)?,
                    message.author.as_str(),
                    place_of(row)?,
                    row.get(0)?,
                ))
            },
        )
        .optional()
    }

    /// Someone else's messages that no run of the position `?5` holds. `?4` is
    /// our own name.
    fn unseen(&self) -> String {
        let Self {
            table,
            author,
            rows,
            ..
        } = self;
        format!(
            "FROM {table} WHERE {rows} AND {author} IS NOT ?4 AND NOT EXISTS ( \
               SELECT 1 FROM read_runs r WHERE r.position_id = ?5 \
               AND r.author = {table}.{author} AND r.stream_epoch = {table}.stream_epoch \
               AND {table}.stream_seq BETWEEN r.first_seq AND r.last_seq)"
        )
    }
}

/// What of `conversation` has been read. Nothing, when no position is stored.
///
/// # Errors
/// The query failed, or a row is malformed.
pub fn load(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
) -> rusqlite::Result<ReadPosition> {
    match Key::of(conversation).position(conn, owner_key)? {
        Some(id) => load_at(conn, id),
        None => Ok(ReadPosition::default()),
    }
}

fn load_at(conn: &Connection, id: i64) -> rusqlite::Result<ReadPosition> {
    let epoch = conn.query_row(
        "SELECT epoch FROM read_positions WHERE id = ?1",
        [id],
        |row| epoch_at(row, 0),
    )?;
    let mut stmt = conn.prepare_cached(
        "SELECT author, stream_epoch, first_seq, last_seq FROM read_runs WHERE position_id = ?1",
    )?;
    let runs = stmt
        .query_map([id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Epoch::restored(crate::row::get_u64(row, 1)?),
                crate::row::get_u64(row, 2)?,
                crate::row::get_u64(row, 3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let runs = runs.iter().map(|(author, epoch, first, last)| SeenRun {
        author,
        epoch: *epoch,
        first: *first,
        last: *last,
    });
    ReadPosition::restored(epoch, runs)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
}

/// Every position of `owner_key`, for its other devices.
///
/// # Errors
/// The query failed, or a row is malformed.
pub fn all(
    conn: &Connection,
    owner_key: &str,
) -> rusqlite::Result<Vec<(ConversationRef, ReadPosition)>> {
    let mut stmt = conn.prepare(
        "SELECT id, kind, conversation_id, community_id FROM read_positions \
         WHERE owner_key = ?1 ORDER BY kind, community_id, conversation_id",
    )?;
    let named = stmt
        .query_map([owner_key], |row| {
            Ok((row.get::<_, i64>(0)?, conversation_in(row)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    named
        .into_iter()
        .map(|(id, conversation)| Ok((conversation, load_at(conn, id)?)))
        .collect()
}

/// Replace what is stored of `key` with `position`. `false` when the community,
/// friend or group it belongs to is not held here.
fn store(
    tx: &Connection,
    owner: &str,
    key: &Key<'_>,
    position: &ReadPosition,
) -> rusqlite::Result<bool> {
    let epoch = position.epoch().map(|e| sql_seq(e.get())).transpose()?;
    let id = match key.position(tx, owner)? {
        Some(id) => {
            tx.execute(
                "UPDATE read_positions SET epoch = ?2 WHERE id = ?1",
                params![id, epoch],
            )?;
            tx.execute("DELETE FROM read_runs WHERE position_id = ?1", [id])?;
            id
        }
        None if key.is_held(tx, owner)? => tx.query_row(
            "INSERT INTO read_positions \
             (owner_key, kind, conversation_id, community_id, peer_key, group_id, epoch) \
             VALUES (?1, ?2, ?3, ?4, CASE WHEN ?2 = 'dm' THEN ?3 END, \
                     CASE WHEN ?2 = 'group_dm' THEN ?3 END, ?5) RETURNING id",
            params![owner, key.kind, key.id, key.community, epoch],
            |row| row.get(0),
        )?,
        None => return Ok(false),
    };
    let mut insert = tx.prepare_cached(
        "INSERT INTO read_runs (position_id, author, stream_epoch, first_seq, last_seq) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for run in position.runs() {
        insert.execute(params![
            id,
            run.author,
            sql_seq(run.epoch.get())?,
            sql_seq(run.first)?,
            sql_seq(run.last)?
        ])?;
    }
    Ok(true)
}

/// Change the position of `conversation`, whole or not at all. Returns whether
/// it changed.
fn change(
    conn: &Connection,
    owner: &str,
    conversation: &ConversationRef,
    with: impl FnOnce(&Connection, &Key<'_>, &mut ReadPosition) -> rusqlite::Result<bool>,
) -> rusqlite::Result<bool> {
    super::friends::atomically(conn, |tx| {
        let key = Key::of(conversation);
        let mut position = load(tx, owner, conversation)?;
        Ok(with(tx, &key, &mut position)? && store(tx, owner, &key, &position)?)
    })
}

/// The user saw `seen` of `conversation`. Only what is held here can be read:
/// a message named that is not, says nothing. Returns whether anything was
/// unread.
///
/// # Errors
/// A read or the write failed; nothing changed.
pub fn mark_read(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
    seen: &Seen,
) -> rusqlite::Result<bool> {
    change(conn, owner_key, conversation, |tx, key, position| {
        let source = Source::of(key);
        let read = match seen {
            Seen::Messages(messages) => {
                let mut held = Vec::with_capacity(messages.len());
                for message in messages {
                    let place = source.place(tx, owner_key, key, message)?;
                    if let Some(place) = place.and_then(|at| at.stream_place) {
                        held.push((message.author.clone(), place));
                    }
                }
                held
            }
            Seen::Everything => {
                let sql = format!(
                    "SELECT {}, stream_epoch, stream_seq {}",
                    source.author,
                    source.unseen()
                );
                let rows = params![
                    owner_key,
                    key.id,
                    Source::third(key),
                    key.ourselves(tx, owner_key)?,
                    key.position(tx, owner_key)?
                ];
                let held = authored(tx.prepare(&sql)?.query_map(rows, author_and_place)?)?;
                held
            }
        };
        position
            .read(read.iter().map(|(author, place)| (author.as_str(), *place)))
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))
    })
}

/// Mark `conversation` unread from the message `from` on, in the epoch
/// `begun` by the time authority. Returns whether it was marked: not when
/// `from` is not held here.
///
/// # Errors
/// A read or the write failed; nothing changed.
pub fn mark_unread(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
    from: &MessageRef,
    begun: Epoch,
) -> rusqlite::Result<bool> {
    change(conn, owner_key, conversation, |tx, key, position| {
        let source = Source::of(key);
        let Some(from) = source.place(tx, owner_key, key, from)? else {
            return Ok(false);
        };
        let sql = format!(
            "SELECT {}, stream_epoch, stream_seq FROM {} WHERE {} AND NOT {}",
            source.author,
            source.table,
            source.rows,
            stands_before(4, source.author, "id")
        );
        let place = BoundPlace::of(Some(&from))?;
        let unread = authored(tx.prepare(&sql)?.query_map(
            params![
                owner_key,
                key.id,
                Source::third(key),
                place.wall,
                place.tick,
                place.author,
                place.epoch,
                place.seq,
                place.row
            ],
            author_and_place,
        )?)?;
        let unread = unread
            .iter()
            .map(|(author, place)| (author.as_str(), *place));
        position.mark_unread(begun, unread);
        Ok(true)
    })
}

/// Take in what another of our devices has read. Returns whether ours changed.
///
/// # Errors
/// The read or the write failed; nothing changed.
pub fn join(
    conn: &Connection,
    owner_key: &str,
    conversation: &ConversationRef,
    other: &ReadPosition,
) -> rusqlite::Result<bool> {
    change(conn, owner_key, conversation, |_, _, position| {
        Ok(position.join(other))
    })
}

/// A friend's conversation goes on under their new key.
///
/// # Errors
/// A write failed.
pub fn rekey_peer(conn: &Connection, owner: &str, old: &str, new: &str) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE read_runs SET author = ?3 WHERE author = ?2 AND position_id IN \
         (SELECT id FROM read_positions WHERE owner_key = ?1 AND kind = ?4 \
          AND conversation_id = ?2)",
        params![owner, old, new, ConversationType::Dm.as_str()],
    )?;
    conn.execute(
        "UPDATE read_positions SET conversation_id = ?3, peer_key = ?3 \
         WHERE owner_key = ?1 AND kind = ?4 AND conversation_id = ?2",
        params![owner, old, new, ConversationType::Dm.as_str()],
    )?;
    Ok(())
}

fn author_and_place(row: &rusqlite::Row<'_>) -> rusqlite::Result<(String, Option<StreamPlace>)> {
    Ok((row.get(0)?, place_of(row)?))
}

/// The rows that have a place, which every row asked for here does.
fn authored(
    rows: impl Iterator<Item = rusqlite::Result<(String, Option<StreamPlace>)>>,
) -> rusqlite::Result<Vec<(String, StreamPlace)>> {
    rows.filter_map(|row| {
        row.map(|(author, place)| place.map(|place| (author, place)))
            .transpose()
    })
    .collect()
}

#[cfg(test)]
#[path = "read_positions_tests.rs"]
mod tests;
