//! Storing a new outbox row, with its local echo, for `HostOutbox::insert`
//! and `HostOutbox::insert_replacing`.

use rekindle_db::repo::messages::NewDm;
use rekindle_db::repo::outbox as repo;
use rekindle_db::rusqlite;
use rekindle_outbox::NewOutboxRow;
use rekindle_types::message::SendState;

use super::DmEcho;

/// Store `row` (`queued`, no attempts) with `echo` at the end of its
/// stream, waiting for the row it names and taking over the dependents it
/// takes over (plan HOL1); its `stream_seq`.
pub(super) fn store(
    conn: &rusqlite::Connection,
    owner: &str,
    row: &NewOutboxRow,
    echo: Option<&DmEcho>,
) -> rusqlite::Result<i64> {
    let dep = repo::latest_with_prefix(conn, owner, &row.stream, &row.waits_for)?;
    let new = repo::NewRow {
        owner_key: owner,
        stream: &row.stream,
        client_id: &row.client_id,
        kind: row.kind.as_str(),
        payload: &row.payload,
        next_at: row.next_at,
        deadline: row.deadline,
        depends_on: dep.as_deref(),
    };
    let dm = echo.map(|e| NewDm {
        owner_key: owner,
        peer_key: &e.peer_key,
        conversation_type: e.conversation_type,
        expire_seconds: e.expire_seconds,
        expire_at: None,
        sender_key: &e.sender_key,
        body: &e.body,
        timestamp: e.timestamp,
        is_read: true,
        message_id: &row.client_id,
        reply_to: e.reply_to.as_deref(),
        send_state: SendState::Queued,
        stream_seq: None,
    });
    let seq = repo::enqueue_with_echo(conn, &new, dm.as_ref())?;
    repo::take_over_dependents(conn, owner, &row.stream, &row.takes_over, &row.client_id)?;
    Ok(seq)
}

/// [`store`] `row` only while the row `replaces` is still unsettled (a
/// settled row is deleted, `repo::settle_in`); `None` with nothing stored.
/// The check and the write run in one database call, and `Db::call` runs
/// each call alone on the identity database's one thread, so no settle
/// (a re-admission's `cancel_rows`) lands between them.
pub(super) fn store_replacing(
    conn: &rusqlite::Connection,
    owner: &str,
    row: &NewOutboxRow,
    replaces: &str,
    echo: Option<&DmEcho>,
) -> rusqlite::Result<Option<i64>> {
    if repo::get(conn, owner, replaces)?.is_none() {
        return Ok(None);
    }
    store(conn, owner, row, echo).map(Some)
}
