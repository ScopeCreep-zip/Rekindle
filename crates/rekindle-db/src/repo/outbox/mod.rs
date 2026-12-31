//! `outbox`, `outbox_streams` and `received`: the storage of
//! `rekindle_outbox` (plan E2.5, D22). The engine owns the policy (state
//! merge, backoff, deadlines); these functions only store what it decides.
//! A row update writes the local echo's `messages.send_state` in the same
//! transaction, so the projection never disagrees with its row.

use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;
use rusqlite::{params, Connection, OptionalExtension as _};

use super::chain_entries::sql_seq;
use super::messages::channel::{self, ChannelMessageInsert};
use super::messages::{insert_dm, NewDm};

/// A send intent to store.
#[derive(Debug, Clone, Copy)]
pub struct NewRow<'a> {
    pub owner_key: &'a str,
    pub stream: &'a str,
    pub client_id: &'a str,
    /// The stream kind's stored form (`rekindle_outbox::StreamKind`).
    pub kind: &'a str,
    pub payload: &'a [u8],
    pub next_at: i64,
    pub deadline: i64,
    /// The client id this row waits for: a handshake in its stream, or
    /// the governance op that creates a forum starter's thread.
    pub depends_on: Option<&'a str>,
    /// The epoch its stream is numbered in ([`stream_epoch`]), or, for the
    /// stream's first row, the one the time authority began for it. `None` for
    /// a stream whose numbers never leave this device.
    pub epoch: Option<Epoch>,
}

/// One stored send intent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub stream: String,
    pub stream_seq: i64,
    pub client_id: String,
    pub kind: String,
    pub payload: Vec<u8>,
    pub state: SendState,
    pub attempts: u32,
    pub next_at: i64,
    pub deadline: i64,
    pub wedge_reason: Option<String>,
    /// When the message was written: its local echo's time, which every
    /// attempt's frame carries, so the peer orders it by when it was
    /// written, not by the attempt that reached them; `None` for a send
    /// with no echo.
    pub written: Option<HybridTime>,
    /// The client id of a row this one waits for.
    pub depends_on: Option<String>,
    /// The epoch its stream is numbered in; every frame that carries
    /// `stream_seq` carries it too.
    pub epoch: Option<Epoch>,
}

/// A row's new scheduling and state, as the engine settled one attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update<'a> {
    pub state: SendState,
    pub attempts: u32,
    pub next_at: i64,
    pub deadline: i64,
    pub wedge_reason: Option<&'a str>,
}

/// Store `rows`, in order, each at the end of its stream with no echo, in
/// one transaction: all or none (an invite's `InviteCreated` and its
/// revoke-unless-landed row, review RV4 M3). Returns each row's
/// `stream_seq`.
///
/// # Errors
/// A write failed; nothing is stored.
pub fn enqueue_all(
    conn: &Connection,
    rows: &[NewRow<'_>],
    additional_writes: impl FnOnce(&Connection) -> rusqlite::Result<()>,
) -> rusqlite::Result<Vec<i64>> {
    let tx = conn.unchecked_transaction()?;
    let seqs = rows
        .iter()
        .map(|row| append(&tx, row, None))
        .collect::<rusqlite::Result<Vec<i64>>>()?;
    additional_writes(&tx)?;
    tx.commit()?;
    Ok(seqs)
}

/// Store `row` at the end of its stream with no echo unless its owner
/// already has a row under its client id, in whatever state: a send whose
/// client id names its content once (a joiner's key at one generation,
/// plan E3.2 D16), which a repeated request must not queue twice. Returns
/// the new row's `stream_seq`, or `None` when the client id was queued.
///
/// # Errors
/// The write failed; nothing is stored.
pub fn enqueue_once(conn: &Connection, row: &NewRow<'_>) -> rusqlite::Result<Option<i64>> {
    let tx = conn.unchecked_transaction()?;
    let queued = tx
        .query_row(
            "SELECT 1 FROM outbox WHERE owner_key = ?1 AND client_id = ?2",
            params![row.owner_key, row.client_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if queued {
        return Ok(None);
    }
    let seq = append(&tx, row, None)?;
    tx.commit()?;
    Ok(Some(seq))
}

/// Replace the payload of our kept row `client_id` with `payload` when
/// `replaceable` accepts its stored one: a repeated [`enqueue_once`] that
/// carries what the first lacked (the joiner's route behind a key row the
/// merge queued without one, plan E3.2 D16). Returns whether it replaced.
///
/// # Errors
/// The read or write failed; nothing changed.
pub fn fill_payload(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    payload: &[u8],
    replaceable: impl FnOnce(&[u8]) -> bool,
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let stored: Option<Vec<u8>> = tx
        .query_row(
            "SELECT payload FROM outbox WHERE owner_key = ?1 AND client_id = ?2",
            params![owner_key, client_id],
            |r| r.get(0),
        )
        .optional()?;
    if !stored.is_some_and(|stored| replaceable(&stored)) {
        return Ok(false);
    }
    tx.execute(
        "UPDATE outbox SET payload = ?3 WHERE owner_key = ?1 AND client_id = ?2",
        params![owner_key, client_id, payload],
    )?;
    tx.commit()?;
    Ok(true)
}

/// Store `row` at the end of its stream, with its local echo if any (written
/// `queued` under the row's client id and seq), inside the caller's
/// transaction (a friend's removal stores its `Unfriended` row with the
/// state, plan audit D-1; a direct message empties the draft it was typed as).
/// Returns the row's `stream_seq`.
///
/// # Errors
/// The write failed.
pub fn append(
    conn: &Connection,
    row: &NewRow<'_>,
    echo: Option<&NewDm<'_>>,
) -> rusqlite::Result<i64> {
    let next = next_number(conn, row)?;
    let echo_id = match echo {
        Some(dm) => {
            let written_ms = sql_seq(dm.time.wall_ms)?;
            let dm = NewDm {
                owner_key: row.owner_key,
                message_id: row.client_id,
                send_state: SendState::Queued,
                stream_place: Some(next.place()?),
                // Our own copy's timer runs from its send (plan E7.1).
                expire_at: rekindle_types::disappearing::expire_at(written_ms, dm.expire_seconds),
                ..*dm
            };
            Some(insert_dm(conn, &dm)?.id)
        }
        None => None,
    };
    insert_row(conn, row, next.seq, echo_id)?;
    Ok(next.seq)
}

/// Store `row`, an entry of our channel posts, at the end of its stream, with
/// the message it shows here, if it has one, written at the same place: both or
/// neither, in the caller's transaction or in one of its own. From then on only
/// the row moves that message's state. A post that waits for its channel's key
/// is `awaiting_key` ([`waiting`]). Returns its place in the stream.
///
/// # Errors
/// The write failed; nothing is stored.
pub fn enqueue_post(
    conn: &Connection,
    row: &NewRow<'_>,
    message: Option<&ChannelMessageInsert<'_>>,
    state: SendState,
) -> rusqlite::Result<StreamPlace> {
    super::friends::atomically(conn, |tx| {
        let next = next_number(tx, row)?;
        let place = next.place()?;
        let echo_id = message
            .map(|message| {
                let placed = ChannelMessageInsert {
                    stream_place: Some(place),
                    send_state: state,
                    ..*message
                };
                channel::insert(tx, &placed)
            })
            .transpose()?;
        insert_row(tx, row, next.seq, echo_id)?;
        if state == SendState::AwaitingKey {
            waiting::hold(tx, row)?;
        }
        Ok(place)
    })
}

/// A number a stream gave out, and the epoch it was given in.
struct Numbered {
    seq: i64,
    epoch: Option<Epoch>,
}

impl Numbered {
    /// The place a message is stored and sent at. A stream that carries
    /// messages has an epoch, so one without is an error, never a bare number.
    fn place(&self) -> rusqlite::Result<StreamPlace> {
        let epoch = self.epoch.ok_or_else(|| {
            rusqlite::Error::ToSqlConversionFailure("a message's stream has no epoch".into())
        })?;
        let seq = u64::try_from(self.seq)
            .map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
        Ok(StreamPlace { epoch, seq })
    }
}

/// The epoch `stream` is numbered in; `None` when it has given out no number
/// yet, or its numbers never leave this device.
///
/// # Errors
/// The query failed.
pub fn stream_epoch(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
) -> rusqlite::Result<Option<Epoch>> {
    let held = conn
        .query_row(
            "SELECT epoch FROM outbox_streams WHERE owner_key = ?1 AND stream = ?2",
            params![owner_key, stream],
            |r| super::time_floors::epoch_at(r, 0),
        )
        .optional()?;
    Ok(held.flatten())
}

/// The next number of `row`'s stream. The first one stores the epoch `row`
/// brings, and every later one is in that epoch.
fn next_number(conn: &Connection, row: &NewRow<'_>) -> rusqlite::Result<Numbered> {
    let begun = row.epoch.map(|e| sql_seq(e.get())).transpose()?;
    conn.query_row(
        "INSERT INTO outbox_streams (owner_key, stream, last_seq, epoch) VALUES (?1, ?2, 1, ?3) \
         ON CONFLICT(owner_key, stream) DO UPDATE SET last_seq = last_seq + 1 \
         RETURNING last_seq, epoch",
        params![row.owner_key, row.stream, begun],
        |r| {
            Ok(Numbered {
                seq: r.get(0)?,
                epoch: super::time_floors::epoch_at(r, 1)?,
            })
        },
    )
}

fn insert_row(
    conn: &Connection,
    row: &NewRow<'_>,
    seq: i64,
    echo_id: Option<i64>,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO outbox (owner_key, stream, stream_seq, client_id, kind, payload, state, \
         attempts, next_at, deadline, wedge_reason, echo_id, depends_on) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', 0, ?7, ?8, NULL, ?9, ?10)",
        params![
            row.owner_key,
            row.stream,
            seq,
            row.client_id,
            row.kind,
            row.payload,
            row.next_at,
            row.deadline,
            echo_id,
            row.depends_on
        ],
    )?;
    Ok(())
}

/// The rows of the streams scoped to one peer (`dm:<peer>`,
/// `friend_handshake:<peer>`; the scope follows the kind's `:`), as a
/// condition on `o` whose peer is the next placeholder's value.
macro_rules! to_peer {
    ($peer:literal) => {
        concat!(
            "o.kind IN ('dm', 'friend_handshake') \
             AND substr(o.stream, instr(o.stream, ':') + 1) = ",
            $peer
        )
    };
}

/// The condition [`to_peer!`] for the friend `f` with a send not settled
/// (`queued`, or `sent` and waiting for the peer).
pub(crate) const UNSETTLED_TO_FRIEND: &str = concat!(
    "EXISTS (SELECT 1 FROM outbox o WHERE o.owner_key = f.owner_key AND ",
    to_peer!("f.public_key"),
    " AND o.state IN ('queued', 'sent'))"
);

/// Delete every row of the streams to `peer` (the friendship ended, or
/// they were blocked or forgotten). Returns how many went.
///
/// # Errors
/// The write failed.
pub fn delete_to_peer(conn: &Connection, owner_key: &str, peer: &str) -> rusqlite::Result<usize> {
    conn.execute(
        concat!(
            "DELETE FROM outbox AS o WHERE o.owner_key = ?1 AND ",
            to_peer!("?2")
        ),
        params![owner_key, peer],
    )
}

/// Project `state` onto `client_id`'s echo, never lowering it (D22: the
/// echo's state is monotone, merged with max). `queued` < `sent` <
/// `delivered` < `read`; `failed` ranks with `sent`, so it replaces an
/// unacked echo but never a `delivered` or `read` one, and a `failed` echo
/// takes any state (a retry queues it again, and its failure reason goes).
/// A re-handed-off in-flight row
/// is `queued` again in the outbox, but its delivered echo stays delivered.
fn project(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    state: SendState,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET send_state = ?3, \
         failure_reason = CASE ?3 WHEN 'failed' THEN failure_reason ELSE NULL END \
         WHERE owner_key = ?1 AND id = \
         (SELECT echo_id FROM outbox WHERE owner_key = ?1 AND client_id = ?2) \
         AND (CASE ?3 WHEN 'awaiting_key' THEN 0 WHEN 'queued' THEN 0 WHEN 'sent' THEN 1 \
         WHEN 'failed' THEN 1 \
         WHEN 'delivered' THEN 2 ELSE 3 END) >= \
         (CASE send_state WHEN 'queued' THEN 0 WHEN 'sent' THEN 1 \
         WHEN 'delivered' THEN 2 WHEN 'read' THEN 3 ELSE -1 END)",
        params![owner_key, client_id, state.as_str()],
    )?;
    Ok(())
}

/// Bring every landed, unacked (`sent`) row of `stream` due at `at` when
/// that is earlier than its `next_at`; how many moved. A later `next_at`
/// is never set, so a sooner re-ask is kept.
///
/// # Errors
/// The write failed; nothing changed.
pub fn reschedule_sent(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    at: i64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE outbox SET next_at = ?3 WHERE owner_key = ?1 AND stream = ?2 \
         AND state = 'sent' AND next_at > ?3",
        params![owner_key, stream, at],
    )
}

/// A row [`update`] stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Updated {
    /// The peer's ack recorded before the row's send landed.
    pub peer_ack: Option<SendState>,
}

/// Store the engine's decision for `client_id`, and project its state onto
/// the local echo. Returns `None` when no row is `client_id`, else the
/// peer's ack [`note_ack`] recorded on it (`delivered` or `read`), read in
/// the same statement, so a landing never misses an ack stored before it.
///
/// # Errors
/// The write failed; nothing changed.
pub fn update(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    change: &Update<'_>,
) -> rusqlite::Result<Option<Updated>> {
    let tx = conn.unchecked_transaction()?;
    let updated = update_in(&tx, owner_key, client_id, change)?;
    tx.commit()?;
    Ok(updated)
}

/// Store a row update in the caller's transaction.
///
/// # Errors
/// The row or its echo could not be updated.
pub fn update_in(
    tx: &rusqlite::Transaction<'_>,
    owner_key: &str,
    client_id: &str,
    change: &Update<'_>,
) -> rusqlite::Result<Option<Updated>> {
    let acked: Option<Option<String>> = tx
        .query_row(
            "UPDATE outbox SET state = ?3, attempts = ?4, next_at = ?5, deadline = ?6, \
             wedge_reason = ?7 WHERE owner_key = ?1 AND client_id = ?2 RETURNING peer_ack",
            params![
                owner_key,
                client_id,
                change.state.as_str(),
                change.attempts,
                change.next_at,
                change.deadline,
                change.wedge_reason
            ],
            |r| r.get(0),
        )
        .optional()?;
    if acked.is_some() {
        project(tx, owner_key, client_id, change.state)?;
    }
    acked
        .map(|ack| {
            Ok(Updated {
                peer_ack: ack.map(|a| parse_state(&a, 0)).transpose()?,
            })
        })
        .transpose()
}

/// Settle `client_id` at `state`: project it onto the local echo and
/// delete the row (the stream head moves past it). Returns whether the
/// row existed.
///
/// # Errors
/// The write failed; nothing changed.
pub fn settle(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    state: SendState,
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let found = settle_in(&tx, owner_key, client_id, state)?.is_some();
    tx.commit()?;
    Ok(found)
}

/// Settle in the caller's transaction. Returns the deleted row's kind.
///
/// # Errors
/// The row or its echo could not be updated.
pub fn settle_in(
    tx: &rusqlite::Transaction<'_>,
    owner_key: &str,
    client_id: &str,
    state: SendState,
) -> rusqlite::Result<Option<String>> {
    project(tx, owner_key, client_id, state)?;
    tx.query_row(
        "DELETE FROM outbox WHERE owner_key = ?1 AND client_id = ?2 RETURNING kind",
        params![owner_key, client_id],
        |row| row.get(0),
    )
    .optional()
}

/// Record that `client_id` from `stream` was applied. `true` the first
/// time; `false` for a resend already applied.
///
/// # Errors
/// The write failed.
pub fn mark_received(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    client_id: &str,
) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "INSERT INTO received (owner_key, stream, client_id) VALUES (?1, ?2, ?3) \
         ON CONFLICT DO NOTHING",
        params![owner_key, stream, client_id],
    )? > 0)
}

/// How many send intents are not settled (D3's `PendingWork`): every row
/// still in the outbox, a wedged `failed` one included.
///
/// # Errors
/// The query failed.
pub fn unsettled_count(conn: &Connection, owner_key: &str) -> rusqlite::Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM outbox WHERE owner_key = ?1",
        params![owner_key],
        |r| r.get(0),
    )
}

mod reads;
use reads::parse_state;
pub use reads::{
    due, expired, get, get_at, latest_with_prefix, next_wake, pending_stream_rows, prefix_rows,
    stored_state, stream_rows, waiting_for_key,
};

mod waiting;
pub use waiting::release_waiting;

mod ending;
mod forum_starters;
pub use forum_starters::{abandon_forum_starters, release_forum_starters};
mod receipts;
pub mod signaling;
mod takeover;
pub use ending::{
    fail_group, fail_to_peer, queue_friend_list, supersede, Ended, ListWrite, FRIEND_LIST_STREAM,
};
pub use receipts::{
    deliver_at, deliver_chain_through, land, note_ack, read_through, reschedule_queued, Landing,
};
pub use takeover::take_over_dependents;

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod tests;

/// Store a row of `stream` (`<kind>:<scope>`) for a test.
#[cfg(test)]
pub(crate) fn queue_for_test(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    client_id: &str,
    payload: &[u8],
) -> i64 {
    let kind = stream.split(':').next().unwrap();
    let row = NewRow {
        owner_key,
        stream,
        client_id,
        kind,
        payload,
        next_at: 0,
        deadline: i64::MAX,
        depends_on: None,
        epoch: Some(Epoch::restored(1)),
    };
    append(conn, &row, None).unwrap()
}
