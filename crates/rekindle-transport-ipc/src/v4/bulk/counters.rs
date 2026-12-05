//! Bulk transfer and heartbeat observability counters.
//!
//! One `Arc<BulkCounters>` per process ([`BulkCounters::process`]),
//! shared across all connections, unless a session's configuration names
//! a set of its own.
//! Incremented at the write task (sent), read task (received), and
//! heartbeat state machine (pong events).
//! Read by status endpoints, Prometheus, TUI.
//!
//! Each field is wrapped in `CachePadded<AtomicU64>` to prevent false
//! sharing between fields written by different threads. On x86-64,
//! CachePadded aligns and pads to 128 bytes (Intel spatial prefetcher
//! pulls 128-byte pairs). Without padding, a rayon worker incrementing
//! `frames_sent` invalidates the cache line containing `pool_acquires`
//! on the pool thread. At 200K connections × 64 chunks/transfer, this
//! causes millions of false-sharing invalidations per bulk batch.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crossbeam_utils::CachePadded;

// Global leak-diagnosis counters. Zero-cost fetch_add(Relaxed).
// Accessible from any thread without passing references.
pub static DIAG_SEND_PLAINTEXT_BYTES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_RECV_PLAINTEXT_BYTES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_RETENTION_STORED_BYTES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_RETENTION_STORED_FRAMES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_RECV_DELIVERED_BYTES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_RECV_DELIVERED_FRAMES: AtomicU64 = AtomicU64::new(0);
// Audit DispatchQueue diagnostics
pub static DIAG_AUDIT_OUTBOUND_PUSHES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_AUDIT_OUTBOUND_PUSH_FAILURES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_AUDIT_INBOUND_PUSHES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_AUDIT_INBOUND_PUSH_FAILURES: AtomicU64 = AtomicU64::new(0);
pub static DIAG_AUDIT_OUTBOUND_POPS: AtomicU64 = AtomicU64::new(0);
pub static DIAG_AUDIT_INBOUND_POPS: AtomicU64 = AtomicU64::new(0);
/// audit_tx channel at zero capacity when a lane task attempted .send().
/// Non-zero means audit_merge is falling behind lane task throughput.
/// Under sustained contention (8×4K120fps + bulk), investigate tokio
/// task scheduling — audit_merge may be starved.
pub static DIAG_AUDIT_TX_BACKPRESSURE: AtomicU64 = AtomicU64::new(0);
/// Bulk decrypt chunks dropped because early_bulk_chunks buffer was full
/// (64 entries). STREAM_OPEN never arrived before 64 chunks accumulated.
/// Non-zero indicates protocol ordering violation or extremely large
/// burst-before-open. Investigate chunk_size vs reassembler creation timing.
pub static DIAG_EARLY_BULK_CHUNKS_DROPPED: AtomicU64 = AtomicU64::new(0);

/// Reset all global diagnostic counters to zero. Called at the start of
/// pressure tests to isolate measurements from prior tests in the same
/// process. Uses Relaxed ordering — counters are diagnostic, not synchronization.
pub fn reset_all_diagnostics() {
    DIAG_SEND_PLAINTEXT_BYTES.store(0, Ordering::Relaxed);
    DIAG_RECV_PLAINTEXT_BYTES.store(0, Ordering::Relaxed);
    DIAG_RETENTION_STORED_BYTES.store(0, Ordering::Relaxed);
    DIAG_RETENTION_STORED_FRAMES.store(0, Ordering::Relaxed);
    DIAG_RECV_DELIVERED_BYTES.store(0, Ordering::Relaxed);
    DIAG_RECV_DELIVERED_FRAMES.store(0, Ordering::Relaxed);
    DIAG_AUDIT_OUTBOUND_PUSHES.store(0, Ordering::Relaxed);
    DIAG_AUDIT_OUTBOUND_PUSH_FAILURES.store(0, Ordering::Relaxed);
    DIAG_AUDIT_INBOUND_PUSHES.store(0, Ordering::Relaxed);
    DIAG_AUDIT_INBOUND_PUSH_FAILURES.store(0, Ordering::Relaxed);
    DIAG_AUDIT_OUTBOUND_POPS.store(0, Ordering::Relaxed);
    DIAG_AUDIT_INBOUND_POPS.store(0, Ordering::Relaxed);
    DIAG_AUDIT_TX_BACKPRESSURE.store(0, Ordering::Relaxed);
    DIAG_EARLY_BULK_CHUNKS_DROPPED.store(0, Ordering::Relaxed);
}

pub struct BulkCounters {
    // Write task
    pub frames_sent: CachePadded<AtomicU64>,
    pub bytes_sent: CachePadded<AtomicU64>,
    // Read task
    pub frames_received: CachePadded<AtomicU64>,
    pub bytes_received: CachePadded<AtomicU64>,
    // Pool thread
    pub pool_acquires: CachePadded<AtomicU64>,
    pub pool_contention_parks: CachePadded<AtomicU64>,
    // Read task
    pub replay_rejections: CachePadded<AtomicU64>,
    pub aead_failures: CachePadded<AtomicU64>,
    // Control loop
    /// PONG received with nonce matching a previous (timed-out) PING.
    /// Not fatal — the peer responded but the response arrived late.
    /// High counts indicate the control loop is under sustained load.
    pub heartbeat_stale_pongs: CachePadded<AtomicU64>,
    /// PONG received with no PING outstanding at all (unsolicited).
    /// May indicate a protocol violation or a very late response after
    /// the nonce was already cleared by a subsequent successful PONG.
    pub heartbeat_unsolicited_pongs: CachePadded<AtomicU64>,
    /// PONG received with nonce matching the current outstanding PING.
    /// Normal operation counter.
    pub heartbeat_pongs_accepted: CachePadded<AtomicU64>,
    /// Pong timeout fired — the peer did not respond within pong_timeout.
    pub heartbeat_pong_timeouts: CachePadded<AtomicU64>,
    // CreditGuard admission
    /// Inbound bulk packets the read task waited to admit: the decrypt
    /// pipeline or the pending-bytes budget was full.
    pub memory_pressure_waits: CachePadded<AtomicU64>,
    // Audit chains
    /// AUDIT_CHECKPOINTs of the outbound chain sent.
    pub audit_checkpoints_sent: CachePadded<AtomicU64>,
    /// The peer's AUDIT_CHECKPOINTs compared with the inbound chain and
    /// found to agree. One that differs ends the session.
    pub audit_checkpoints_verified: CachePadded<AtomicU64>,
    /// Raised at every session event counted ([`Self::event`]): the
    /// heartbeat's and the audit chains' counters. The per-packet
    /// counters do not raise it.
    events: tokio::sync::Notify,
}

static_assertions::assert_impl_all!(BulkCounters: Send, Sync);

impl BulkCounters {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            frames_sent: CachePadded::new(AtomicU64::new(0)),
            frames_received: CachePadded::new(AtomicU64::new(0)),
            bytes_sent: CachePadded::new(AtomicU64::new(0)),
            bytes_received: CachePadded::new(AtomicU64::new(0)),
            pool_acquires: CachePadded::new(AtomicU64::new(0)),
            pool_contention_parks: CachePadded::new(AtomicU64::new(0)),
            replay_rejections: CachePadded::new(AtomicU64::new(0)),
            aead_failures: CachePadded::new(AtomicU64::new(0)),
            heartbeat_stale_pongs: CachePadded::new(AtomicU64::new(0)),
            heartbeat_unsolicited_pongs: CachePadded::new(AtomicU64::new(0)),
            heartbeat_pongs_accepted: CachePadded::new(AtomicU64::new(0)),
            heartbeat_pong_timeouts: CachePadded::new(AtomicU64::new(0)),
            memory_pressure_waits: CachePadded::new(AtomicU64::new(0)),
            audit_checkpoints_sent: CachePadded::new(AtomicU64::new(0)),
            audit_checkpoints_verified: CachePadded::new(AtomicU64::new(0)),
            events: tokio::sync::Notify::new(),
        })
    }

    /// The process's one set, which every session counts into unless its
    /// configuration names another (`SessionConfig::counters`).
    #[must_use]
    pub fn process() -> Arc<Self> {
        static PROCESS: std::sync::OnceLock<Arc<BulkCounters>> = std::sync::OnceLock::new();
        Arc::clone(PROCESS.get_or_init(Self::new))
    }

    /// Count one session event on `counter`, one of this set's heartbeat
    /// or audit counters, and wake whoever waits on the events
    /// ([`Self::until`]).
    pub fn event(&self, counter: &AtomicU64) {
        counter.fetch_add(1, Ordering::Release);
        self.events.notify_waiters();
    }

    /// Wait until `holds` of the counters, looked at again after every
    /// session event ([`Self::event`]): a heartbeat answered or missed, a
    /// checkpoint sent or verified. For an observer of a session's
    /// progress that would otherwise wait a fixed time and hope.
    pub async fn until(&self, holds: impl Fn(&CounterSnapshot) -> bool) {
        loop {
            let event = self.events.notified();
            tokio::pin!(event);
            // Registered before the counters are read: an event between
            // the read and the wait is not missed.
            event.as_mut().enable();
            if holds(&self.snapshot()) {
                return;
            }
            event.await;
        }
    }

    pub fn record_sent(&self, frames: u64, bytes: u64) {
        self.frames_sent.fetch_add(frames, Ordering::Relaxed);
        self.bytes_sent.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn record_received(&self, frames: u64, bytes: u64) {
        self.frames_received.fetch_add(frames, Ordering::Relaxed);
        self.bytes_received.fetch_add(bytes, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> CounterSnapshot {
        CounterSnapshot {
            frames_sent: self.frames_sent.load(Ordering::Relaxed),
            frames_received: self.frames_received.load(Ordering::Relaxed),
            bytes_sent: self.bytes_sent.load(Ordering::Relaxed),
            bytes_received: self.bytes_received.load(Ordering::Relaxed),
            pool_acquires: self.pool_acquires.load(Ordering::Relaxed),
            pool_contention_parks: self.pool_contention_parks.load(Ordering::Relaxed),
            replay_rejections: self.replay_rejections.load(Ordering::Relaxed),
            aead_failures: self.aead_failures.load(Ordering::Relaxed),
            heartbeat_stale_pongs: self.heartbeat_stale_pongs.load(Ordering::Acquire),
            heartbeat_unsolicited_pongs: self.heartbeat_unsolicited_pongs.load(Ordering::Acquire),
            heartbeat_pongs_accepted: self.heartbeat_pongs_accepted.load(Ordering::Acquire),
            heartbeat_pong_timeouts: self.heartbeat_pong_timeouts.load(Ordering::Acquire),
            memory_pressure_waits: self.memory_pressure_waits.load(Ordering::Relaxed),
            audit_checkpoints_sent: self.audit_checkpoints_sent.load(Ordering::Acquire),
            audit_checkpoints_verified: self.audit_checkpoints_verified.load(Ordering::Acquire),
        }
    }
}

impl std::fmt::Debug for BulkCounters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.snapshot().fmt(f)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CounterSnapshot {
    pub frames_sent: u64,
    pub frames_received: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub pool_acquires: u64,
    pub pool_contention_parks: u64,
    pub replay_rejections: u64,
    pub aead_failures: u64,
    pub heartbeat_stale_pongs: u64,
    pub heartbeat_unsolicited_pongs: u64,
    pub heartbeat_pongs_accepted: u64,
    pub heartbeat_pong_timeouts: u64,
    pub memory_pressure_waits: u64,
    pub audit_checkpoints_sent: u64,
    pub audit_checkpoints_verified: u64,
}
