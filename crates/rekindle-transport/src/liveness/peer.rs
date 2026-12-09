//! Sender observations (RH1r-c S1–S5): missing replies prompt a paced
//! profile re-read. Authenticated frames reset the reachability estimate.

use rekindle_route::liveness::{Fetched, PeerLiveness, Suspicion};
use tokio::time::Instant;

use super::Liveness;

impl Liveness {
    /// A send to `peer` that expects an answer went out (S1).
    pub fn sent(&self, peer: &str) {
        self.peers
            .lock()
            .entry(peer.to_string())
            .or_default()
            .sent(Instant::now());
    }

    /// An authenticated frame from `peer` arrived (S5); `true` when the
    /// peer was shown unreachable until now.
    pub fn heard(&self, peer: &str) -> bool {
        self.peers
            .lock()
            .get_mut(peer)
            .is_some_and(PeerLiveness::heard)
    }

    /// Start a due suspect round, returning whether reachability just changed.
    pub fn begin_round(&self, peer: &str) -> Option<bool> {
        let now = Instant::now();
        let mut peers = self.peers.lock();
        let state = peers.get_mut(peer)?;
        (state.before_send(now) == Suspicion::Refetch).then(|| state.begin_round(now))
    }

    /// A read of `peer`'s route record found `seq`.
    pub fn observe(&self, peer: &str, record: &str, seq: u32) -> Fetched {
        self.peers
            .lock()
            .entry(peer.to_string())
            .or_default()
            .observe(record, seq)
    }
}
