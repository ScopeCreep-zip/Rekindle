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

/// Forget our writer for `conversation` (a peer, 64 hex, or a group, 32
/// hex) once its conversation no longer writes the record that writer
/// owns (decision 67 item 2, #113 invariant I4): a request cancelled or
/// expired, a block, their removal of us, a rotated key's old
/// conversation, a leave, a removal or leave that a restart cut short, a
/// writer left in the vault by a creation that failed after saving it, or
/// one whose record is no longer the conversation's. Under the gate, with
/// the check every chain write passes (`gated_port::goes_on`): a request,
/// re-add or rejoin made since keeps the writer it made.
pub async fn forget_ended(host: &dyn FriendHost, conversation: &str) {
    let gate = ParticipantGate::lock(host, conversation).await;
    let Some(record_key) = host.saved_writer_key(&gate) else {
        return;
    };
    let chain = if conversation.len() == 64 {
        super::WrittenChain::Peer(conversation.to_string())
    } else {
        super::WrittenChain::Group(conversation.to_string())
    };
    match super::gated_port::goes_on(host, &chain, &record_key).await {
        Ok(false) => host.forget_participant_writer(&gate),
        Ok(true) => {}
        Err(e) => {
            tracing::warn!(error = %e, "chain writer not forgotten: its conversation is unreadable");
        }
    }
}
