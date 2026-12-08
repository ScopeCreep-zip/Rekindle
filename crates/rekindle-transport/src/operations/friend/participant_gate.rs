//! The gate around our chain to one peer or group (decision 67 item 2,
//! defect 53). Each write of the chain holds it for that one write
//! ([`super::gated_port`]), and every change that ends the conversation
//! holds it while it commits and forgets our writer. So an ending waits for
//! at most the one write in flight, and every write after it is refused.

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
