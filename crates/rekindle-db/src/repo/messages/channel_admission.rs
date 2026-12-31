//! Reader-side channel post placeholders.

use rekindle_types::dto::channel_message::PostRefusal;
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::HybridTime;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{stands_before, BoundPlace};
use crate::repo::chain_entries::sql_seq;

/// A stored verdict. The Host adds the user-facing text when it serves history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum PostStatus {
    Pending,
    Refused { reason: PostRefusal },
}

/// A pending or refused post in a channel history page.
#[derive(Debug)]
pub struct Placeholder {
    pub sender: String,
    pub message_id: String,
    pub time: HybridTime,
    pub stream_place: StreamPlace,
    pub status: PostStatus,
}

impl Placeholder {
    /// Where it stands in its channel or thread.
    #[must_use]
    pub fn place(&self) -> HistoryPlace {
        HistoryPlace::of(self.time, &self.sender, Some(self.stream_place), 0)
    }
}

/// The keys and metadata of a post as its verified chain carries them.
#[derive(Clone, Copy)]
pub struct Post<'a> {
    pub owner: &'a str,
    pub community: &'a str,
    pub stream: &'a str,
    pub sender: &'a str,
    pub message: &'a str,
    pub record: &'a str,
    pub time: HybridTime,
    pub stream_place: StreamPlace,
}

/// Store a verdict or clear the placeholder when admission finishes.
///
/// # Errors
/// The write or status serialization failed.
pub fn set(
    conn: &Connection,
    post: Post<'_>,
    status: Option<PostStatus>,
) -> rusqlite::Result<bool> {
    let changed = if let Some(status) = status {
        let json = serde_json::to_string(&status)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
        conn.execute(
            "INSERT INTO channel_post_admission
                (owner_key, community_id, stream_id, sender, message_id, member_record, timestamp, tick,
                 stream_seq, status, stream_epoch)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT (owner_key, community_id, stream_id, sender, message_id)
             DO UPDATE SET status = excluded.status WHERE status != excluded.status",
            params![post.owner, post.community, post.stream, post.sender, post.message,
                post.record, sql_seq(post.time.wall_ms)?, post.time.tick,
                sql_seq(post.stream_place.seq)?, json, sql_seq(post.stream_place.epoch.get())?],
        )?
    } else {
        conn.execute(
            "DELETE FROM channel_post_admission
             WHERE owner_key = ?1 AND community_id = ?2 AND stream_id = ?3 AND sender = ?4 AND message_id = ?5",
            params![post.owner, post.community, post.stream, post.sender, post.message],
        )?
    };
    Ok(changed != 0)
}

/// Read the newest placeholders in the requested history page.
///
/// # Errors
/// The query failed or a stored status did not decode.
pub fn page(
    conn: &Connection,
    owner: &str,
    community: &str,
    stream: &str,
    before: Option<&HistoryPlace>,
    limit: u32,
) -> rusqlite::Result<Vec<Placeholder>> {
    let mut query = conn.prepare(&format!(
        "SELECT sender, message_id, timestamp, tick, stream_epoch, stream_seq, status
         FROM channel_post_admission
         WHERE owner_key = ?1 AND community_id = ?2 AND stream_id = ?3 AND {}
         ORDER BY timestamp DESC, tick DESC, sender DESC, stream_epoch DESC, stream_seq DESC LIMIT ?4",
        // A placeholder is no row of `messages`: its place says 0.
        stands_before(5, "sender", "0")
    ))?;
    let place = BoundPlace::of(before)?;
    let rows = query.query_map(
        params![
            owner,
            community,
            stream,
            limit,
            place.wall,
            place.tick,
            place.author,
            place.epoch,
            place.seq,
            place.row
        ],
        decode_placeholder,
    )?;
    rows.collect()
}

/// The stored placeholder for one post.
///
/// # Errors
/// The query failed or the stored status did not decode.
pub fn get(conn: &Connection, post: Post<'_>) -> rusqlite::Result<Option<Placeholder>> {
    conn.query_row(
        "SELECT sender, message_id, timestamp, tick, stream_epoch, stream_seq, status
         FROM channel_post_admission
         WHERE owner_key = ?1 AND community_id = ?2 AND stream_id = ?3 AND sender = ?4 AND message_id = ?5",
        params![post.owner, post.community, post.stream, post.sender, post.message],
        decode_placeholder,
    )
    .optional()
}

fn decode_placeholder(row: &Row<'_>) -> rusqlite::Result<Placeholder> {
    Ok(Placeholder {
        sender: row.get(0)?,
        message_id: row.get(1)?,
        time: super::time_of(row)?,
        stream_place: StreamPlace {
            epoch: Epoch::restored(crate::row::get_u64(row, 4)?),
            seq: crate::row::get_u64(row, 5)?,
        },
        status: crate::row::get_json(row, "status")?,
    })
}

/// Member records with an unresolved cut. Their cursor still covers the entry.
///
/// # Errors
/// The query failed.
pub fn pending_records(
    conn: &Connection,
    owner: &str,
    community: &str,
) -> rusqlite::Result<Vec<String>> {
    let mut query = conn.prepare(
        "SELECT DISTINCT member_record FROM channel_post_admission
         WHERE owner_key = ?1 AND community_id = ?2 AND json_extract(status, '$.status') = 'pending'
         ORDER BY member_record",
    )?;
    let rows = query.query_map(params![owner, community], |row| row.get(0))?;
    rows.collect()
}
