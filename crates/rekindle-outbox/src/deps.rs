//! What the engine needs from its host: the storage of its rows, the send
//! attempt, the clock and randomness, and the delivery of a state change.
//! Implemented once, over the identity database, by
//! `rekindle-node/src/host/adapters/outbox/`.

use async_trait::async_trait;
use rekindle_types::message::{DeliveryRetry, SendState};
use rekindle_utils::random::RandomSource;
use rekindle_utils::time::Clock;

use crate::state::{Moved, PeerAck};
use crate::stream::StreamKind;

/// A storage failure.
#[derive(Debug, thiserror::Error)]
pub enum OutboxError {
    #[error("outbox storage: {0}")]
    Storage(String),
    /// The row's kind is the engine's to settle, never the user's to retry
    /// (a call media key, whose deadline is its session's end).
    #[error("a {} row is not retried by the user", .0.as_str())]
    NotRetryable(StreamKind),
}

/// A send intent to store at the end of its stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewOutboxRow {
    pub stream: String,
    pub client_id: String,
    pub kind: StreamKind,
    pub payload: Vec<u8>,
    pub next_at: i64,
    pub deadline: i64,
    /// The client-id prefixes of the row of its stream this one waits for
    /// (plan HOL1, lead decision 47): the newest row of the stream still
    /// unsettled whose client id starts with one of them, resolved when the
    /// row is stored; empty when it waits for none.
    pub waits_for: Vec<String>,
    /// The client-id prefixes of the rows of its stream whose dependents
    /// this row takes over when stored: a row waiting for one of them waits
    /// for this row instead (plan HOL1: a first contact still waiting for
    /// the peer's prekey record settles `sent` once it commits its
    /// PreKeyInit, so what waited for it waits for that PreKeyInit's
    /// receipt). Empty for any other row.
    pub takes_over: Vec<String>,
}

/// What a cumulative `DmAck` covers (register 2026-10-24).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// One entry, by stream seq.
    Seq(i64),
    /// Every entry of our chain through this chain seq.
    ChainThrough(i64),
}

/// One stored send intent. Times are ms since the epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub stream: String,
    pub stream_seq: i64,
    pub client_id: String,
    pub kind: StreamKind,
    pub payload: Vec<u8>,
    pub state: SendState,
    pub attempts: u32,
    pub next_at: i64,
    pub deadline: i64,
    pub wedge_reason: Option<String>,
    /// When the message was written (its local echo's time), which each
    /// attempt's frame carries; `None` for a send with no echo.
    pub sent_at: Option<i64>,
    /// The client id of the row of its stream this one waits for (plan
    /// HOL1): it is not attempted while that row is unsettled, and fails
    /// with it.
    pub depends_on: Option<String>,
}

/// A row's state and schedule after the engine decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowUpdate {
    pub state: SendState,
    pub attempts: u32,
    pub next_at: i64,
    pub deadline: i64,
    pub wedge_reason: Option<String>,
    /// The user's Retry: `state` (`queued`) is the one move down the
    /// lattice, from `failed`; otherwise `state` only merges forward.
    pub retry: bool,
}

/// How one send attempt went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttemptOutcome {
    /// The frame left this device. A row of a kind that
    /// [`StreamKind::awaits_ack`] waits for the peer; any other settles
    /// `sent`.
    Sent,
    /// The frame left this device, and this row waits for the peer's
    /// acknowledgement of it whatever its kind (`Unfriended`, settled by
    /// `UnfriendedAck` or its deadline), re-sent meanwhile.
    Awaiting,
    /// The peer's own reply received the frame (an `app_call`'s receipt):
    /// the row settles `delivered`.
    Receipted,
    /// The frame left as the hint, and its chain append (`frame`, as
    /// framed for this attempt) goes to its stream's appender (the DM
    /// pump): the row stays `queued`, is not attempted again while the
    /// append is in flight, and lands on [`OutboxDeps::append`]'s outcome.
    Appending(Vec<u8>),
    /// As [`Self::Appending`], but the hint did not leave (the peer's
    /// route was evicted and awaits an answer, or none was usable): the
    /// row is marked hint-waiting ([`OutboxDeps::mark_hint_waiting`]), so
    /// its landing keeps an earlier schedule and a route install brings it
    /// forward ([`OutboxDeps::bring_hint_forward`]) to be hinted again
    /// (defect 175).
    AppendingNoHint(Vec<u8>),
    /// A landed chain row was attempted again (a re-ask) and its hint did
    /// not leave: it stays `sent` and is scheduled as [`Self::Sent`] would
    /// be, marked hint-waiting until a hint leaves (defect 175).
    SentNoHint,
    /// The frame (this datagram, as framed for this attempt) goes as an
    /// `app_call` that the stream's appender runs ([`OutboxDeps::call`]),
    /// beside the stream's later rows (a `StreamRecord`): the attempt
    /// returns without awaiting the answer, the row is not attempted again
    /// while the call is in flight, and the call's outcome settles the row
    /// while it is still unsettled.
    Calling(Vec<u8>),
    /// The frame went as an `app_call` and no answer came within the call
    /// timeout, or the peer could not take it (a NAK, a retry-later): it
    /// may be lost. Veilid's `app_call` is the one send whose loss is seen
    /// (a question waits for its answer, 0.5.8 `rpc_app_call.rs:36`, and
    /// times out at `:135`; an `app_message` is a statement, `rpc_app_message.rs:24`).
    /// The row counts as sent and is sent again after its kind's
    /// [`StreamKind::unanswered_retry`], not its first re-ask: nothing else
    /// will answer it (live finding L-DM1).
    Unanswered,
    /// It could not be sent now (no route, no sender yet); try again.
    Deferred,
    /// It can never be sent as it stands (`prekey_rejected`): the row
    /// fails and wedges its stream until Retry or Discard.
    Wedged(String),
    /// It is no longer worth sending (a call media key a later rotation
    /// replaced, or whose recipient left): the row settles `failed` with
    /// the reason, unsent, and leaves its stream, so the rows behind it go
    /// on.
    Superseded(String),
}

/// A row's state as the user sees it, published on every change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateChange {
    pub stream: String,
    pub stream_seq: i64,
    pub client_id: String,
    pub kind: StreamKind,
    pub state: SendState,
    pub wedge_reason: Option<String>,
    /// Set on an unanswered attempt's change: the row is retried, with
    /// this count and next attempt (plan §3.0 lane 1); `None` otherwise.
    pub retry: Option<DeliveryRetry>,
}

impl StateChange {
    pub(crate) fn of(row: &OutboxRow, state: SendState, wedge_reason: Option<String>) -> Self {
        Self {
            stream: row.stream.clone(),
            stream_seq: row.stream_seq,
            client_id: row.client_id.clone(),
            kind: row.kind,
            state,
            wedge_reason,
            retry: None,
        }
    }

    /// `row` at `state` after its `attempts`th attempt went unanswered,
    /// due again at `next_at`.
    pub(crate) fn retrying(row: &OutboxRow, state: SendState, attempts: u32, next_at: i64) -> Self {
        Self {
            retry: Some(DeliveryRetry {
                attempts,
                next_attempt_at: next_at,
            }),
            ..Self::of(row, state, None)
        }
    }
}

/// The engine's host.
/// Whether a row with `outcome` stays ahead of its stream's later rows
/// (`queued` or wedged): they must not be attempted past it.
#[must_use]
pub fn holds_back(outcome: &AttemptOutcome) -> bool {
    matches!(
        outcome,
        AttemptOutcome::Deferred | AttemptOutcome::Wedged(_)
    )
}

/// Whether the rows of `row`'s stream after it must wait after `outcome`:
/// on an ordered stream ([`StreamKind::ordered`]) a row that stays behind
/// ([`holds_back`]) stops the run; on a dependency stream (`friend_handshake`,
/// plan HOL1) nothing in a run waits for another row of it (a row whose
/// dependency is unsettled is never due), so the run goes on.
#[must_use]
pub fn stops_stream(row: &OutboxRow, outcome: &AttemptOutcome) -> bool {
    row.kind.ordered() && holds_back(outcome)
}

/// How a landing left a row ([`OutboxDeps::land`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    /// No `queued` row: gone, or landed already (a second landing is a no-op).
    Unchanged,
    /// `sent` now, waiting for the peer's ack.
    Waiting,
    /// The peer's ack was in: settled at this state.
    Settled(SendState),
}

#[async_trait]
pub trait OutboxDeps: Send + Sync {
    /// The local echo written with a row (a direct message's `messages`
    /// row), in the same transaction.
    type Echo: Send + 'static;

    fn clock(&self) -> &dyn Clock;
    fn rng(&self) -> &dyn RandomSource;

    /// Store `row` (`queued`, no attempts) with `echo`; its `stream_seq`.
    async fn insert(&self, row: NewOutboxRow, echo: Self::Echo) -> Result<i64, OutboxError>;
    /// The unsettled rows due at `now` that no stream head blocks.
    async fn due(&self, now: i64) -> Result<Vec<OutboxRow>, OutboxError>;
    /// The unsettled rows of `stream`, in `stream_seq` order.
    async fn stream_rows(&self, stream: &str) -> Result<Vec<OutboxRow>, OutboxError>;
    /// The unsettled rows of every stream whose name starts with `prefix`
    /// (one call session's `media_key` streams), in stream and
    /// `stream_seq` order.
    async fn prefix_rows(&self, prefix: &str) -> Result<Vec<OutboxRow>, OutboxError>;
    /// The unsettled rows whose deadline is at or before `now`.
    async fn expired(&self, now: i64) -> Result<Vec<OutboxRow>, OutboxError>;
    /// The earliest due time or deadline of an unsettled row.
    async fn next_wake(&self) -> Result<Option<i64>, OutboxError>;
    async fn row(&self, client_id: &str) -> Result<Option<OutboxRow>, OutboxError>;
    /// Bring each `sent` row of `stream` due at `at` when that is earlier
    /// than its `next_at`; how many moved.
    async fn reschedule_sent(&self, stream: &str, at: i64) -> Result<usize, OutboxError>;
    async fn row_at(&self, stream: &str, stream_seq: i64)
        -> Result<Option<OutboxRow>, OutboxError>;
    /// Store `update` for `client_id`, its state merged through the lattice
    /// against the row's state as stored now, read in the same storage call
    /// ([`crate::state::apply`], `Step::Update` or, for `retry`,
    /// `Step::Retry`), and project it; a row past `queued` with the peer's
    /// ack noted settles at it. `None` when no row is `client_id`.
    async fn update(
        &self,
        client_id: &str,
        update: &RowUpdate,
    ) -> Result<Option<Moved>, OutboxError>;
    /// Record the peer's `ack` on `client_id` while its send has not landed
    /// (`queued`; the higher ack stays), durably and atomically against
    /// [`Self::update`]; how the shown state moved. `None` when the row is
    /// past `queued` or gone.
    async fn note_ack(&self, client_id: &str, ack: PeerAck) -> Result<Option<Moved>, OutboxError>;
    /// `client_id`'s append is handed off: store `attempts` and `next_at`
    /// only while the row is `queued`, so a row that landed meanwhile is
    /// never lowered (D22 monotone state, review LV22 M2).
    async fn reschedule_queued(
        &self,
        client_id: &str,
        attempts: u32,
        next_at: i64,
    ) -> Result<(), OutboxError>;
    /// The landing input of `client_id` (D22's two-input settle; research
    /// `prod_research_batch9.md` Q2), the only write that lands a row: a
    /// `queued` row becomes `sent`, due at `next_at` after `attempts`, and
    /// settles at the peer's ack when that is already on it, in one
    /// transaction. A row past `queued`, or gone, is left as it is. A
    /// hint-waiting row keeps its own `next_at` when that is earlier (a
    /// route install brought it forward while it was landing).
    async fn land(
        &self,
        client_id: &str,
        attempts: u32,
        next_at: i64,
    ) -> Result<Landed, OutboxError>;
    /// Mark `client_id`'s hint as waiting (its hint did not leave) or
    /// cleared (a hint left). A row gone is left as it is.
    async fn mark_hint_waiting(&self, client_id: &str, waiting: bool) -> Result<(), OutboxError>;
    /// The hint-waiting rows of `stream` not settled and due after `now`
    /// are due at `now`, whatever their state (a landed row's hint is
    /// owed); how many moved.
    async fn bring_hint_forward(&self, stream: &str, now: i64) -> Result<usize, OutboxError>;
    /// Of `stream_seqs` (rows of `stream`, a chain stream), the ones whose
    /// entry our own chain records as landed: the evidence a landing that
    /// no append reported (a late completion, the maintenance tick's
    /// append, a restart) leaves.
    async fn on_chain(&self, stream: &str, stream_seqs: &[i64]) -> Result<Vec<i64>, OutboxError>;
    /// Settle `client_id` at `state` merged through the lattice against the
    /// row as stored now, in the same storage call
    /// ([`crate::state::apply`], `Step::Settle`): project it and remove the
    /// row. `None` when no row is `client_id` (another input settled it).
    async fn settle(&self, client_id: &str, state: SendState)
        -> Result<Option<Moved>, OutboxError>;
    /// The peer read `stream` (scope `scope`) through `up_to`: raise every
    /// echo at or below it to `read` and settle its rows still waiting, in
    /// one transaction; the entries raised, as `(stream_seq, client_id)`.
    /// A covered row not landed (`queued`) is marked read, as an early ack
    /// is ([`note_ack`](Self::note_ack)), and settles on its landing.
    async fn read_through(
        &self,
        stream: &str,
        scope: &str,
        up_to: i64,
    ) -> Result<Vec<(i64, String)>, OutboxError>;
    /// The peer holds the entries `cover` names of `stream` (to `scope`):
    /// each echo there below `delivered` becomes it, row or none (an ack
    /// that finds no row still raises the stored state), and the landed
    /// rows settle, in one transaction; the entries raised. A covered row
    /// not landed keeps the ack and settles on its landing.
    async fn deliver(
        &self,
        stream: &str,
        scope: &str,
        cover: Cover,
    ) -> Result<Vec<(i64, String)>, OutboxError>;
    /// Record a received client id; `false` when it was already applied.
    async fn mark_received(&self, stream: &str, client_id: &str) -> Result<bool, OutboxError>;
    async fn unsettled_count(&self) -> Result<u64, OutboxError>;

    /// Send `row` once.
    async fn attempt(&self, row: &OutboxRow) -> AttemptOutcome;
    /// Send `rows`, the due rows of one stream in `stream_seq` order, once
    /// each, stopping after the first that stays behind ([`stops_stream`]):
    /// the outcomes of the rows attempted, a prefix of `rows`; the rest
    /// were not attempted. A host whose send carries several rows at once
    /// (the `dm` chain's page, plan E2.B F2) overrides it.
    async fn attempt_stream(&self, rows: &[OutboxRow]) -> Vec<AttemptOutcome> {
        let mut outcomes = Vec::with_capacity(rows.len());
        for row in rows {
            let outcome = self.attempt(row).await;
            let stop = stops_stream(row, &outcome);
            outcomes.push(outcome);
            if stop {
                break;
            }
        }
        outcomes
    }
    /// Append `frames` (rows handed off by [`AttemptOutcome::Appending`],
    /// each its frame and `stream_seq`, in order) to `stream`'s chain: the
    /// outcomes of a prefix, as [`Self::attempt_stream`]'s (`Sent` for
    /// each landed). Only a host whose attempt hands appends off is asked.
    async fn append(
        &self,
        kind: StreamKind,
        stream: &str,
        frames: &[(Vec<u8>, i64)],
    ) -> Vec<AttemptOutcome>;
    /// Run the call an attempt handed off ([`AttemptOutcome::Calling`]):
    /// `frame` to the peer of `stream` as an `app_call`, its outcome as
    /// [`Self::attempt`]'s (`Sent` on the peer's receipt, `Unanswered` when
    /// none came). Only a host whose attempt hands calls off is asked.
    async fn call(&self, kind: StreamKind, stream: &str, frame: Vec<u8>) -> AttemptOutcome;
    /// Deliver a state change to the user's windows and frontends.
    fn publish(&self, change: StateChange);
}
