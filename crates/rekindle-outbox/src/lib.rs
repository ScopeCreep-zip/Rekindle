//! `rekindle-outbox` (plan E2.5, D22): the one owner of every send intent.
//! A send is a row in an ordered stream, written with its local echo in
//! one transaction, attempted by `next_at` until it settles. Its state is
//! one vocabulary (`queued < sent < delivered < read`, plus `failed`),
//! merged monotonically ([`state::merge`]); `delivered` comes only from
//! the peer. Each row carries a deadline (`DELIVERY_HORIZON`, D24); past
//! it the row fails and wedges its stream until Retry (same client id) or
//! Discard. The engine runs over [`OutboxDeps`]; it holds no SQL and no
//! transport.

mod appender;
mod deps;
mod engine;
mod landing;
mod reask;
mod receipt;
mod signaling;
pub mod state;
mod stream;

pub use deps::{
    holds_back, stops_stream, AttemptOutcome, Cover, Landed, NewOutboxRow, OutboxDeps, OutboxError,
    OutboxRow, RowUpdate, StateChange,
};
pub use engine::{
    Deadline, Enqueued, Entry, Outbox, DEADLINE_REASON, KEY_DID_NOT_ARRIVE, OUTBOX_DEADLINE,
};
pub use signaling::{pack_signaling, unpack_signaling};
pub use state::{Moved, PeerAck, StateInput, StoredSend};
pub use stream::{
    OutboxRetry, StreamKind, DM_APPEND_DEADLINE, DM_FIRST_REASK, SIGNALING_T1, SIGNALING_T2,
};

#[cfg(test)]
mod tests;
