//! The gate around our dm chain to one peer (decision 67 item 2, defect
//! 53). Every write of the chain holds it from the moment it checks that
//! the conversation goes on until its write returns, and every change that
//! ends the conversation holds it while it forgets our writer and commits.
//! So a removal waits for a write already running, and a write that starts
//! after the removal finds the conversation ended and writes nothing: no
//! entry lands on a removed friend's chain, and no record is made for them.

use std::sync::Arc;

use super::error::FriendError;
use super::host::FriendHost;
use super::state;

/// The held gate for `peer` (`FriendStores::participant_gate`): proof, for
/// the calls that take it, that the caller holds it.
pub struct ParticipantGate {
    peer: String,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl ParticipantGate {
    /// Wait for and hold the gate for `peer`.
    pub async fn lock(host: &dyn FriendHost, peer: &str) -> Self {
        let gate = host.stores().participant_gate(peer);
        Self {
            peer: peer.to_string(),
            _held: Arc::clone(&gate).lock_owned().await,
        }
    }

    /// The peer whose gate this is.
    #[must_use]
    pub fn peer(&self) -> &str {
        &self.peer
    }

    /// Whether the conversation takes a record of ours: a request we sent
    /// or an accepted friend (`friends::takes_participant_record`), read
    /// while the gate is held, so no ending commits between this read and
    /// the caller's write.
    ///
    /// # Errors
    /// The read failed.
    pub async fn takes_record(&self, host: &dyn FriendHost) -> Result<bool, FriendError> {
        let (owner, peer) = (state::owner(host)?, self.peer.clone());
        state::db_call!(host, "read friendship", move |conn| {
            rekindle_db::repo::friends::takes_participant_record(conn, &owner, &peer)
        })
        .await
    }
}

/// The gate for `peer`, held, once their conversation is read to go on:
/// the caller writes our chain to them while it holds it.
///
/// # Errors
/// They are not a sent request or an accepted friend (nothing is written
/// to them), or the read failed (nothing is written; the outbox attempts
/// the row again).
pub(crate) async fn open(
    host: &dyn FriendHost,
    peer: &str,
) -> Result<ParticipantGate, FriendError> {
    let gate = ParticipantGate::lock(host, peer).await;
    if gate.takes_record(host).await? {
        Ok(gate)
    } else {
        Err(FriendError::NotFound(
            "not a friend: nothing is written to our chain to them".into(),
        ))
    }
}

/// Forget our writer for `peer` once their conversation no longer takes a
/// record (decision 67 item 2): a request cancelled or expired, a block,
/// their removal of us, a rotated key's old conversation, a removal that a
/// restart cut short, or a writer left in the vault by a creation that
/// failed after saving it. Under the gate, and only when the conversation
/// ended: a request or re-add made since the ending keeps the fresh writer
/// it made (the forget is keyed by peer, not by record).
pub async fn forget_ended(host: &dyn FriendHost, peer: &str) {
    let gate = ParticipantGate::lock(host, peer).await;
    match gate.takes_record(host).await {
        Ok(false) => host.forget_participant_writer(gate.peer()),
        Ok(true) => {}
        Err(e) => {
            tracing::warn!(error = %e, "dm participant writer not forgotten: friendship unreadable");
        }
    }
}
