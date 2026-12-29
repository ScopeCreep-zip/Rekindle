//! A read marker sent again into a peer's newer route (plan E2.5, D22). A
//! `ReadUpTo` is a statement: Veilid takes it locally even into a route
//! that is dead at its owner, so its outbox row settles `sent` with
//! nothing to say it arrived, and the peer consumes it once. The owner's
//! evidence that its route died is a new publication, so when a read of
//! the peer's published route (profile subkey 6) finds a seq above the
//! highest seen this unlock, the highest read position we already sent
//! that peer is queued again, on the receipts' coalescer: it is checked
//! against the setting and the friendship as it leaves, and held while
//! Invisible. A position is a state, so a second copy is idempotent and
//! never lowers the peer's view.
//!
//! Only a position already sent is re-sent: it is recorded when its row's
//! attempt left this device ([`released`]), past the setting, the
//! friendship and the Invisible hold, never when it was only held. The
//! first seq seen in an unlock has no position recorded yet, so it sends
//! nothing. A lower or equal seq (a delayed read of an older publication)
//! sends nothing. Each peer's entry goes on unfriend and block, and all on
//! lock: the state is the unlocked identity's alone and bounded by its
//! peers. Memory only: after a restart a lost marker stays lost until the
//! next read sends a newer one.
//!
//! A `DmAck` has no replay of its own: the peer re-hints the entries it
//! has no ack for (`dm::outbox::rehint`), and a re-hinted entry is
//! committed and acknowledged again (`direct::handlers::apply`).

use std::collections::HashMap;

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_types::epoch::StreamPlace;

use super::ack;
use crate::operations::friend::FriendHost;

/// Per peer, the read position we sent and the highest seq of its
/// published route seen, this unlock.
#[derive(Debug, Default)]
pub struct ReadReplay {
    by_peer: HashMap<String, PeerReads>,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct PeerReads {
    /// The latest `ReadUpTo` that left this device.
    sent: Option<StreamPlace>,
    /// The highest seq of the peer's published route read.
    route_seq: Option<u32>,
}

impl ReadReplay {
    /// A `ReadUpTo` at `position` left this device for `peer`.
    fn sent(&mut self, peer: &str, position: StreamPlace) {
        let reads = self.by_peer.entry(peer.to_owned()).or_default();
        reads.sent = reads.sent.max(Some(position));
    }

    /// A read of `peer`'s published route found `seq`: the position to
    /// send again when `seq` is above every seq seen this unlock.
    fn route_read(&mut self, peer: &str, seq: u32) -> Option<StreamPlace> {
        let reads = self.by_peer.entry(peer.to_owned()).or_default();
        if reads.route_seq.is_some_and(|seen| seq <= seen) {
            return None;
        }
        reads.route_seq = Some(seq);
        reads.sent
    }

    /// Forget `peer` (an unfriend, a block).
    pub fn forget(&mut self, peer: &str) {
        self.by_peer.remove(peer);
    }

    /// Forget everyone (lock).
    pub fn clear(&mut self) {
        self.by_peer.clear();
    }
}

/// `body`'s row attempt to `peer` left this device: a read marker is
/// recorded as sent.
pub(super) fn released(host: &dyn FriendHost, peer: &str, body: &DirectBody) {
    if let DirectBody::ReadUpTo(read) = body {
        host.stores().read_replay.lock().sent(peer, read.place);
    }
}

/// A read of `peer`'s published route, already installed, found `seq`:
/// on an advance, the read position we sent goes again (see the module
/// doc). Called from a profile watch's hinted read, a profile read and
/// a suspect round.
pub fn route_read(host: &dyn FriendHost, peer: &str, seq: u32) {
    let replay = host.stores().read_replay.lock().route_read(peer, seq);
    if let Some(position) = replay {
        tracing::debug!(seq, "peer route advanced: our read position queued again");
        ack::hold_read(host, peer, position);
    }
}

/// Forget `peer`'s entry (an unfriend, a block).
pub fn forget(host: &dyn FriendHost, peer: &str) {
    host.stores().read_replay.lock().forget(peer);
}

#[cfg(test)]
#[path = "read_replay_tests.rs"]
mod tests;
