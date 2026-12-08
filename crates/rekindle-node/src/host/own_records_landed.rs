//! The own-records stage's end (plan E2.5 FC3): our records are on the
//! network, not only written. A durable write that missed is held by the
//! pool and re-pushed (at the ready edge when the network was not ready),
//! so the stage stays `Pending` until the pool reports every held write of
//! our records landed; split from `own_records.rs`.

use rekindle_records::port::{RecordPort, SetOutcome};
use rekindle_transport::TransportNode;

/// Wait until the pool holds no write of `records`. Subscribed before the
/// first look, so a write that settles in between is not missed; a held
/// write that never lands keeps the stage waiting (the caller's stop ends
/// it).
pub(super) async fn landed(pool: &dyn RecordPort, records: &[String]) {
    let mut settled = pool.settled();
    loop {
        let waiting = pool
            .held_writes()
            .iter()
            .any(|(record, _)| records.contains(record));
        if !waiting {
            return;
        }
        tracing::debug!("own records: waiting for held writes to land");
        if let Err(tokio::sync::broadcast::error::RecvError::Closed) = settled.recv().await {
            return;
        }
    }
}

/// Log an own-record write that `outcome` says missed: a miss on a ready
/// network is a failed attempt (WARN); one while the network is not ready
/// was never sent, only held for the ready edge (debug).
pub(super) fn missed(transport: &TransportNode, outcome: &SetOutcome, what: &'static str) {
    if !outcome.missed() {
        return;
    }
    if transport.shared().public_internet_ready() {
        tracing::warn!(?outcome, what, "own records: write not stored at consensus");
    } else {
        tracing::debug!(?outcome, what, "own records: write held, network not ready");
    }
}
