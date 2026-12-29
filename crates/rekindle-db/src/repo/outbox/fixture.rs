//! The rows and echoes the outbox's tests queue.

use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::{ConversationType, SendState};
use rusqlite::Connection;

use super::{NewRow, Update};
use crate::repo::fixture::OWNER;
use crate::repo::messages::{own_message, DmRow, NewDm};

/// Our own message `id`, as its echo is stored.
pub(super) fn own_dm(conn: &Connection, owner: &str, id: &str) -> rusqlite::Result<Option<DmRow>> {
    own_message(conn, owner, ConversationType::Dm, id)
}

/// A `dm` row for `stream`, in epoch 5.
pub(super) fn row<'a>(stream: &'a str, client_id: &'a str, next_at: i64) -> NewRow<'a> {
    NewRow {
        owner_key: OWNER,
        stream,
        client_id,
        kind: "dm",
        payload: b"frame",
        next_at,
        deadline: 1_000,
        depends_on: None,
        epoch: Some(Epoch::restored(5)),
    }
}

/// The place of number `seq` in the epoch [`row`] brings.
pub(super) fn place(seq: u64) -> StreamPlace {
    StreamPlace {
        epoch: Epoch::restored(5),
        seq,
    }
}

/// The echo of a message to `bob`.
pub(super) fn echo() -> NewDm<'static> {
    NewDm {
        owner_key: OWNER,
        peer_key: "bob",
        conversation_type: ConversationType::Dm,
        expire_seconds: 0,
        expire_at: None,
        sender_key: OWNER,
        body: "hi",
        time: HybridTime::unordered(1),
        stream_place: None,
        message_id: "ignored",
        reply_to: None,
        send_state: SendState::Delivered,
    }
}

/// A row that landed: `sent`, asked again at `next_at`.
pub(super) fn sent(attempts: u32, next_at: i64) -> Update<'static> {
    Update {
        state: SendState::Sent,
        attempts,
        next_at,
        deadline: 1_000,
        wedge_reason: None,
    }
}

/// A row moved to `state` on its first attempt.
pub(super) fn at(state: SendState) -> Update<'static> {
    Update {
        state,
        attempts: 1,
        next_at: 0,
        deadline: 1_000,
        wedge_reason: None,
    }
}
