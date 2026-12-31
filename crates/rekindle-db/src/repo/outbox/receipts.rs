//! The peer's receipts on our rows (D22): an early `DmAck` or `ReadUpTo`
//! is shown on the echo at once and kept on a row not landed.

use rusqlite::{params, Connection};

use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::message::SendState;

use crate::repo::chain_entries::sql_seq;

/// The peer read our stream to `peer_key` (`stream`) through `up_to`: every
/// echo of that epoch at or below it not yet `read` becomes `read`, and the
/// rows still waiting there settle (the peer holds them), in one
/// transaction. A number of another epoch says nothing about this one's. The
/// echoes raised, as `(stream_seq, client_id)`.
///
/// # Errors
/// The write failed; nothing changed.
pub fn read_through(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    peer_key: &str,
    up_to: StreamPlace,
) -> rusqlite::Result<Vec<(i64, String)>> {
    let range = Covered {
        epoch: up_to.epoch,
        first: 0,
        last: sql_seq(up_to.seq)?,
    };
    ack_range(conn, owner_key, (stream, peer_key), range, SendState::Read)
}

/// The peer holds the entry at `place` of our stream to `peer_key` (one a
/// `DmAck` names): its echo below `delivered` becomes `delivered`, whether
/// or not its row is still here (an ack that finds no row still raises the
/// stored state), and its row settles if it landed, in one transaction.
/// The echoes raised.
///
/// # Errors
/// The write failed; nothing changed.
pub fn deliver_at(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    peer_key: &str,
    place: StreamPlace,
) -> rusqlite::Result<Vec<(i64, String)>> {
    let seq = sql_seq(place.seq)?;
    let range = Covered {
        epoch: place.epoch,
        first: seq,
        last: seq,
    };
    ack_range(
        conn,
        owner_key,
        (stream, peer_key),
        range,
        SendState::Delivered,
    )
}

/// The peer applied our chain to `peer_key` through chain seq `through` (a
/// cumulative `DmAck`): every entry it carried (`chain_entries`, chain seq
/// to stream seq, in the epoch the stream is numbered in; a `StreamRecord`
/// row is not on the chain and is not covered) is delivered as
/// [`deliver_at`] does, in one transaction.
///
/// # Errors
/// The write failed; nothing changed.
pub fn deliver_chain_through(
    conn: &Connection,
    owner_key: &str,
    stream: &str,
    peer_key: &str,
    through: i64,
) -> rusqlite::Result<Vec<(i64, String)>> {
    let tx = conn.unchecked_transaction()?;
    let Some(epoch) = super::stream_epoch(&tx, owner_key, stream)? else {
        // The stream has given out no number, so nothing of it is held.
        return Ok(Vec::new());
    };
    // Only the entries with something left to raise or settle.
    let seqs: Vec<i64> = {
        let mut stmt = tx.prepare(
            "SELECT c.stream_seq FROM chain_entries c WHERE c.owner_key = ?1 AND c.peer = ?2 \
             AND c.chain_seq <= ?3 AND (EXISTS (SELECT 1 FROM outbox o WHERE o.owner_key = ?1 \
             AND o.stream = ?4 AND o.stream_seq = c.stream_seq) OR EXISTS (SELECT 1 FROM \
             messages m WHERE m.owner_key = ?1 AND m.conversation_id = ?2 \
             AND m.conversation_type = 'dm' AND m.sender_key = ?1 \
             AND m.stream_epoch = ?5 AND m.stream_seq = c.stream_seq \
             AND m.send_state NOT IN ('delivered', 'read'))) \
             ORDER BY c.stream_seq",
        )?;
        let rows = stmt.query_map(
            params![owner_key, peer_key, through, stream, sql_seq(epoch.get())?],
            |r| r.get(0),
        )?;
        rows.collect::<rusqlite::Result<Vec<i64>>>()?
    };
    let mut raised = Vec::new();
    for seq in seqs {
        raised.extend(ack_range_in(
            &tx,
            owner_key,
            (stream, peer_key),
            Covered {
                epoch,
                first: seq,
                last: seq,
            },
            SendState::Delivered,
        )?);
    }
    tx.commit()?;
    Ok(raised)
}

/// The entries `first..=last` of one epoch of a stream.
#[derive(Clone, Copy)]
struct Covered {
    epoch: Epoch,
    first: i64,
    last: i64,
}

fn ack_range(
    conn: &Connection,
    owner_key: &str,
    stream: (&str, &str),
    range: Covered,
    ack: SendState,
) -> rusqlite::Result<Vec<(i64, String)>> {
    let tx = conn.unchecked_transaction()?;
    let raised = ack_range_in(&tx, owner_key, stream, range, ack)?;
    tx.commit()?;
    Ok(raised)
}

/// The peer's `ack` (`delivered` or `read`) of the entries `covered`, inside
/// the caller's transaction. Our rows are of the epoch the stream is numbered
/// in, so an ack of another one touches only the echoes that carry it.
fn ack_range_in(
    tx: &Connection,
    owner_key: &str,
    (stream, peer_key): (&str, &str),
    covered: Covered,
    ack: SendState,
) -> rusqlite::Result<Vec<(i64, String)>> {
    let (lo, hi) = (covered.first, covered.last);
    let current = super::stream_epoch(tx, owner_key, stream)? == Some(covered.epoch);
    // A covered row whose append has not landed (`queued`: the peer read
    // the hint first) keeps the ack, not settled: it settles on its
    // landing, as an early `DmAck` does (live A/B finding 42 follow-up).
    // Its echo shows the ack now (D22: the state comes from the peer; the
    // landing only lets the row go). `read` is never lowered.
    let marked = {
        let mut stmt = tx.prepare(
            "UPDATE outbox SET peer_ack = ?5 WHERE owner_key = ?1 AND stream = ?2 \
             AND ?6 AND stream_seq BETWEEN ?3 AND ?4 AND state = 'queued' \
             AND (peer_ack IS NULL OR (peer_ack != 'read' AND peer_ack != ?5)) \
             RETURNING stream_seq, client_id",
        )?;
        let rows = stmt.query_map(
            params![owner_key, stream, lo, hi, ack.as_str(), current],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        rows.collect::<rusqlite::Result<Vec<(i64, String)>>>()?
    };
    for (_, client_id) in &marked {
        project_ack(tx, owner_key, client_id, ack)?;
    }
    let mut raised = {
        let mut stmt = tx.prepare(
            "UPDATE messages SET send_state = ?5 WHERE owner_key = ?1 \
             AND conversation_id = ?2 AND conversation_type = 'dm' AND sender_key = ?1 \
             AND stream_epoch = ?7 AND stream_seq BETWEEN ?3 AND ?4 \
             AND message_id IS NOT NULL AND send_state != 'read' AND send_state != ?5 \
             AND NOT (?8 AND EXISTS (SELECT 1 FROM outbox o \
             WHERE o.owner_key = ?1 AND o.stream = ?6 AND o.stream_seq = messages.stream_seq \
             AND o.state = 'queued')) RETURNING stream_seq, message_id",
        )?;
        let rows = stmt.query_map(
            params![
                owner_key,
                peer_key,
                lo,
                hi,
                ack.as_str(),
                stream,
                sql_seq(covered.epoch.get())?,
                current
            ],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        rows.collect::<rusqlite::Result<Vec<(i64, String)>>>()?
    };
    raised.extend(marked);
    raised.sort();
    tx.execute(
        "DELETE FROM outbox WHERE owner_key = ?1 AND stream = ?2 \
         AND ?5 AND stream_seq BETWEEN ?3 AND ?4 AND state != 'queued'",
        params![owner_key, stream, lo, hi, current],
    )?;
    Ok(raised)
}

/// Record the peer's `ack` (`delivered` or `read`; the higher one stays) on
/// `client_id` while its send has not landed (`queued`, live A/B finding
/// 42). Returns whether it was recorded; `false` when the row is past
/// `queued` or gone, and the ack settles it instead.
///
/// # Errors
/// The write failed; nothing changed.
pub fn note_ack(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    ack: SendState,
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let noted = tx.execute(
        "UPDATE outbox SET peer_ack = CASE WHEN peer_ack = 'read' THEN 'read' ELSE ?3 END \
         WHERE owner_key = ?1 AND client_id = ?2 AND state = 'queued'",
        params![owner_key, client_id, ack.as_str()],
    )? > 0;
    if noted {
        project_ack(&tx, owner_key, client_id, ack)?;
    }
    tx.commit()?;
    Ok(noted)
}

/// Show the peer's `ack` on `client_id`'s echo at once (D22: `delivered`
/// and `read` come from the peer), never lowering a `read`.
fn project_ack(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    ack: SendState,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET send_state = ?3 WHERE owner_key = ?1 AND message_id = ?2 \
         AND sender_key = ?1 AND send_state != 'read'",
        params![owner_key, client_id, ack.as_str()],
    )?;
    Ok(())
}

/// How [`land`] left a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// No `queued` row is `client_id`: it is gone or landed already (a
    /// landing is monotone, so a second one is a no-op).
    Unchanged,
    /// The row is `sent` now, waiting for the peer's ack.
    Waiting,
    /// The peer's ack was in: the row settled at this state.
    Settled(SendState),
}

/// The landing input of `client_id` (D22's two-input settle; research
/// `prod_research_batch9.md` Q2): a `queued` row becomes `sent`, due at
/// `next_at` after `attempts`, and when the peer's ack is already on it
/// the row settles at that ack, both in one transaction, so the landing
/// and the ack ([`ack_range_in`], [`note_ack`]) settle the row whichever
/// comes last. A row past `queued`, or gone, is left as it is.
///
/// # Errors
/// The write failed; nothing changed.
pub fn land(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    attempts: u32,
    next_at: i64,
) -> rusqlite::Result<Landing> {
    use rusqlite::OptionalExtension;
    let tx = conn.unchecked_transaction()?;
    let acked: Option<Option<String>> = tx
        .query_row(
            "UPDATE outbox SET state = 'sent', attempts = ?3, next_at = ?4, wedge_reason = NULL \
             WHERE owner_key = ?1 AND client_id = ?2 AND state = 'queued' RETURNING peer_ack",
            params![owner_key, client_id, attempts, next_at],
            |r| r.get(0),
        )
        .optional()?;
    let landing = match acked {
        None => Landing::Unchanged,
        Some(None) => {
            super::project(&tx, owner_key, client_id, SendState::Sent)?;
            Landing::Waiting
        }
        Some(Some(ack)) => {
            let state = match super::parse_state(&ack, 0)? {
                SendState::Read => SendState::Read,
                _ => SendState::Delivered,
            };
            super::project(&tx, owner_key, client_id, state)?;
            tx.execute(
                "DELETE FROM outbox WHERE owner_key = ?1 AND client_id = ?2",
                params![owner_key, client_id],
            )?;
            Landing::Settled(state)
        }
    };
    tx.commit()?;
    Ok(landing)
}

/// `client_id`'s append is handed off: count the attempt and set when it
/// is due again, only while it is still `queued` (review LV22 M2). A row
/// that landed (or settled) while its hint was sent is never lowered back
/// to `queued`. Returns whether the row was still queued.
///
/// # Errors
/// The write failed.
pub fn reschedule_queued(
    conn: &Connection,
    owner_key: &str,
    client_id: &str,
    attempts: u32,
    next_at: i64,
) -> rusqlite::Result<bool> {
    let n = conn.execute(
        "UPDATE outbox SET attempts = ?3, next_at = ?4, wedge_reason = NULL \
         WHERE owner_key = ?1 AND client_id = ?2 AND state = 'queued'",
        params![owner_key, client_id, attempts, next_at],
    )?;
    Ok(n > 0)
}

#[cfg(test)]
#[path = "receipts_tests.rs"]
mod tests;
