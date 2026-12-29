//! A send intent as the database stores it, numbered in its stream's epoch.

use rekindle_db::repo::{outbox as repo, time_floors};
use rekindle_db::rusqlite::{self, Connection};
use rekindle_outbox::{NewOutboxRow, StreamKind};
use rekindle_types::epoch::Epoch;
use rekindle_types::hybrid_time::TimeScope;

use crate::host::time::TimeAuthority;

/// `row` as it is stored. Called on the one thread that gives out stream
/// numbers, just before the row is.
pub(super) fn new_row<'a>(
    conn: &Connection,
    clock: &TimeAuthority,
    owner: &'a str,
    row: &'a NewOutboxRow,
    depends_on: Option<&'a str>,
) -> rusqlite::Result<repo::NewRow<'a>> {
    Ok(repo::NewRow {
        owner_key: owner,
        stream: &row.stream,
        client_id: &row.client_id,
        kind: row.kind.as_str(),
        payload: &row.payload,
        next_at: row.next_at,
        deadline: row.deadline,
        depends_on,
        epoch: epoch_of(conn, clock, owner, row)?,
    })
}

/// The epoch `row`'s stream is numbered in: the one it has, or, for its first
/// row, one the time authority begins now. That one is on disk before any row
/// carries it; if the row is then not stored, the epoch is skipped.
fn epoch_of(
    conn: &Connection,
    clock: &TimeAuthority,
    owner: &str,
    row: &NewOutboxRow,
) -> rusqlite::Result<Option<Epoch>> {
    let Some(scope) = time_scope(row.kind, &row.stream) else {
        return Ok(None);
    };
    if let Some(held) = repo::stream_epoch(conn, owner, &row.stream)? {
        return Ok(Some(held));
    }
    let begun = clock.begin_epoch(&scope);
    time_floors::begin_epoch(conn, owner, &scope, begun.time, begun.epoch)?;
    Ok(Some(begun.epoch))
}

/// Whose time a stream's numbers belong to; `None` for one whose numbers never
/// leave this device.
fn time_scope(kind: StreamKind, stream: &str) -> Option<TimeScope> {
    let (_, scope) = stream.split_once(':')?;
    match kind {
        StreamKind::Dm => Some(TimeScope::Dm(scope.to_owned())),
        StreamKind::GroupDm => Some(TimeScope::GroupDm(scope.to_owned())),
        // `<community>:<channel>`, and a community id may hold a colon.
        StreamKind::ChannelPost => {
            let (community, _) = scope.rsplit_once(':')?;
            Some(TimeScope::Community(community.to_owned()))
        }
        StreamKind::FriendHandshake
        | StreamKind::DhtWrite
        | StreamKind::MediaKey
        | StreamKind::GovernanceOp
        | StreamKind::MekTransfer
        | StreamKind::Bootstrap
        | StreamKind::Signaling => None,
    }
}

#[cfg(test)]
#[path = "new_row_tests.rs"]
mod tests;
