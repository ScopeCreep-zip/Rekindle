//! Shared session state — distributed across lane tasks via RwLock.
//!
//! The Control lane task is the exclusive writer. All other lane tasks
//! are readers. RwLock contention is negligible: the Control lane writes
//! on a session state transition only.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::RwLock;

use crate::v4::wire::capability::CapabilityBits;
use crate::v4::session::state::SessionState;

/// Session state shared across all lane tasks.
///
/// # Ownership model
///
/// - **Control lane task:** exclusive writer (via `state.write()`):
///   session state transitions and the shutdown flag.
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
    /// Session is shutting down. Set by Control lane on FIN receipt.
    /// Checked by Data lane before accepting new streams.
    /// Checked by Handoff lane before accepting new arena setup.
    pub shutting_down: bool,

    /// Current session state (Established, Draining, etc).
    pub session_state: SessionState,

    /// Active capabilities negotiated at handshake.
    pub capabilities: CapabilityBits,
}

/// Thread-safe shared state handle. All lane tasks hold a clone.
pub type SessionStateHandle = Arc<RwLock<SharedSessionState>>;

impl SharedSessionState {
    /// Check if the session is shutting down.
    #[inline]
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down
    }
}

// ── Audit chain link snapshots ──────────────────────────────────

/// A chain link audit_merge publishes and lane tasks read whole: a reader
/// sees a link the chain held, never parts of two.
pub struct PublishedLink(RwLock<[u8; 32]>);

impl PublishedLink {
    #[must_use]
    pub fn new(initial: [u8; 32]) -> Self {
        Self(RwLock::new(initial))
    }

    pub fn store(&self, link: [u8; 32]) {
        *self.0.write() = link;
    }

    #[must_use]
    pub fn load(&self) -> [u8; 32] {
        *self.0.read()
    }
}

/// The audit chains' positions, published by audit_merge and read by lane
/// tasks for the frames that report them (STREAM_ACK, STREAM_FIN,
/// AUDIT_PROOF, PING). Comparisons of the chains are made in audit_merge,
/// on the chains themselves, never on these snapshots.
///
/// `outbound_seq_watch` is a tokio::sync::watch channel that the audit_merge
/// task sends to every time outbound_next_seq advances. The Data lane
/// subscribes to it for FIN readiness re-check. Without this, FIN readiness
/// is only checked when outbound_audit_wake or pending_fin_rx fires, which
/// misses advances that happen after both arms have already returned.
pub struct SharedAuditLinks {
    pub inbound_link: PublishedLink,
    pub outbound_link: PublishedLink,
    /// The anchor of the outbound chain's current key epoch.
    pub outbound_anchor: PublishedLink,
    /// Next expected outbound session_seq — published by audit_merge
    /// after every outbound chain drain. Read by Data lane for FIN
    /// readiness gate: `outbound_next_seq > last_chunk_seq` means
    /// all audit links for the transfer's chunks have been processed.
    pub outbound_next_seq: AtomicU64,
    /// Global inbound progress, published by audit_merge after every
    /// inbound chain drain: every inbound session_seq below it, across all
    /// lanes, is chained. Sent to the peer as PING and PONG
    /// `remote_next_seq`.
    pub recv_next_seq: AtomicU64,
    /// Watch channel for outbound_next_seq advances. audit_merge sends
    /// after every outbound drain. Data lane subscribes for FIN readiness
    /// re-check. The AtomicU64 remains for lock-free reads; the watch
    /// provides the wake signal that the atomic cannot.
    pub outbound_seq_watch_tx: tokio::sync::watch::Sender<u64>,
    pub outbound_seq_watch_rx: tokio::sync::watch::Receiver<u64>,
}

impl SharedAuditLinks {
    pub fn new(initial_link: [u8; 32]) -> Self {
        let (outbound_seq_watch_tx, outbound_seq_watch_rx) = tokio::sync::watch::channel(0u64);
        Self {
            inbound_link: PublishedLink::new(initial_link),
            outbound_link: PublishedLink::new(initial_link),
            outbound_anchor: PublishedLink::new(initial_link),
            outbound_next_seq: AtomicU64::new(0),
            recv_next_seq: AtomicU64::new(0),
            outbound_seq_watch_tx,
            outbound_seq_watch_rx,
        }
    }

    /// Notify subscribers that outbound_next_seq has advanced.
    /// Called by audit_merge after every outbound chain drain.
    pub fn notify_outbound_advance(&self, next_seq: u64) {
        self.outbound_next_seq.store(next_seq, Ordering::Release);
        let _ = self.outbound_seq_watch_tx.send(next_seq);
    }
}
