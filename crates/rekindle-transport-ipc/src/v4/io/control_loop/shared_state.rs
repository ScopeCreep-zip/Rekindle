//! Shared session state — distributed across lane tasks via RwLock.
//!
//! The Control lane task is the exclusive writer. All other lane tasks
//! are readers. RwLock contention is negligible: the Control lane writes
//! on a session state transition only.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use parking_lot::RwLock;

use crate::v4::audit::chain::Statement;
use crate::v4::session::state::SessionState;

/// Session state shared across all lane tasks.
///
/// # Ownership model
///
/// - **Control lane task:** exclusive writer (via `state.write()`):
///   session state transitions. A closing session is one whose state is
///   `Draining`: every lane's frame gate reads it
///   (`SessionState::allows`).
/// - **All other lane tasks:** readers (via `state.read()`).
///
/// The session's keys are not here: the encoder and decoder hold them
/// (`io::encode`, `io::decode`), and a rotation installs the next epoch's
/// (`handlers::channel::rotate`).
///
/// # Lock discipline
///
/// Either lock is held for a field read or write only: never across AEAD
/// seal/open, a hash, network I/O or a channel send.
pub struct SharedSessionState {
    /// Current session state (Established, Draining, etc).
    pub session_state: SessionState,
}

/// Thread-safe shared state handle. All lane tasks hold a clone.
pub type SessionStateHandle = Arc<RwLock<SharedSessionState>>;

// ── Audit chain link snapshots ──────────────────────────────────

/// What audit_merge publishes of a chain and lane tasks read whole: a
/// reader sees a position the chain held with its link there, never parts
/// of two.
pub struct Published(RwLock<Statement>);

impl Published {
    /// A chain at its start: nothing chained, its link the anchor.
    #[must_use]
    pub fn new(anchor: [u8; 32]) -> Self {
        Self(RwLock::new(Statement { next_seq: 0, link: anchor }))
    }

    pub fn store(&self, statement: Statement) {
        *self.0.write() = statement;
    }

    #[must_use]
    pub fn load(&self) -> Statement {
        *self.0.read()
    }
}

/// The audit chains' positions, published by audit_merge and read by lane
/// tasks for the frames that state them (STREAM_ACK, PING) and by a
/// connection's handle. Comparisons of the chains are made in audit_merge,
/// on the chains themselves, never on these snapshots.
pub struct SharedAuditLinks {
    /// The inbound chain: what this end has chained of the peer's packets.
    pub inbound: Published,
    /// The outbound chain: what this end has chained of its own.
    pub outbound: Published,
    /// Global inbound progress, published by audit_merge after every
    /// inbound chain drain: every inbound session_seq below it, across all
    /// lanes, is chained. Sent to the peer as PING and PONG
    /// `remote_next_seq`.
    pub recv_next_seq: AtomicU64,
}

impl SharedAuditLinks {
    pub fn new(initial_link: [u8; 32]) -> Self {
        Self {
            inbound: Published::new(initial_link),
            outbound: Published::new(initial_link),
            recv_next_seq: AtomicU64::new(0),
        }
    }
}
