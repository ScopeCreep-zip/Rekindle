//! The rest of a friendship's life on the receive side: a rejection, being
//! unfriended (and the ack of our own unfriend), a friend's profile moving,
//! and the crossing-request auto-accept.

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId};
use rekindle_db::repo::friends::Column;
use rekindle_types::friend::FriendshipState;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::IncomingFriendRequest;
use crate::operations::dm;
use crate::operations::friend::{list_record, presence_key, state, FriendHost};

/// A friend's profile moved to a new record: watch that one instead.
/// Whether it is done (`false`: the store failed).
pub(crate) async fn on_profile_key_rotated(
    host: &dyn FriendHost,
    sender: &str,
    new_key: &str,
) -> bool {
    if !state::is_accepted(host, sender) {
        return true;
    }
    if !state::write_set(
        host,
        sender,
        Column::DhtRecordKey,
        Some(new_key.to_string()),
    )
    .await
    {
        return false;
    }
    state::update(host, sender, |f| {
        f.dht_record_key = Some(new_key.to_string());
    });
    host.unwatch_friend(sender).await;
    host.watch_friend(sender, new_key).await;
    host.publish(SubscriptionEvent::Friend(FriendEvent::ProfileKeyRotated {
        peer_key: sender.to_string(),
        new_profile_dht_key: new_key.to_string(),
    }));
    tracing::info!(from = %sender, new_key = %new_key, "friend rotated their profile DHT key");
    true
}

/// The peer confirms our `Unfriended`: nothing more is queued to them.
/// Whether it is done (`false`: the queue was not cleared).
pub(crate) async fn on_unfriended_ack(host: &dyn FriendHost, sender: &str) -> bool {
    if !state::acknowledge_unfriended(host, sender).await {
        return false;
    }
    host.publish(SubscriptionEvent::Friend(FriendEvent::RemoveAcknowledged {
        peer_key: sender.to_string(),
    }));
    tracing::info!(from = %sender, "received UnfriendedAck — our Unfriended row settled");
    true
}

/// The peer removed us: the friend, any request and anything queued to
/// them go with the session (one transaction), they get our ack, their
/// watch stops and our friend-list record follows. Whether it is done
/// (`false`: nothing was deleted).
pub(crate) async fn on_unfriended(host: &dyn FriendHost, sender: &str) -> bool {
    if !matches!(
        state::friendship(host, sender),
        Some(FriendshipState::PendingOut | FriendshipState::Accepted)
    ) {
        tracing::debug!(from = %sender, "ignoring Unfriended from non-friend");
        return true;
    }
    // The ack is framed under the session before the removal deletes it,
    // and committed once the removal stands (live A/B 2026-10-23: framed
    // after, it found no session and was never sent, so the peer re-sent
    // its Unfriended until the deadline).
    // Under our chain's gate (defect 53, I1): a write in flight lands
    // first, none after their removal of us, and our writer goes in the
    // same hold. The removal applies only to a friendship that goes on
    // (I2): one that ended meanwhile is a logged no-op.
    let gate = crate::operations::friend::ParticipantGate::lock(host, sender).await;
    let ack = dm::handshake::frame_now(host, sender, &DirectBody::UnfriendedAck).await;
    host.revoke_ring_acks(sender);
    match state::write_unfriended(host, sender).await {
        state::Written::Applied => {}
        state::Written::Unchanged => {
            tracing::debug!("Unfriended for a friendship that already ended");
            return true;
        }
        state::Written::Failed => return false,
    }
    host.forget_participant_writer(&gate);
    drop(gate);
    match ack {
        Ok(ack) => {
            if let Err(e) = dm::handshake::commit_framed(host, sender, ack).await {
                tracing::warn!(to = %sender, error = %e, "UnfriendedAck not committed to the outbox");
            }
        }
        Err(e) => tracing::warn!(to = %sender, error = %e, "UnfriendedAck not framed"),
    }
    state::take(host, sender);
    // Their row is gone, and the ack is receipted, not on our chain.
    host.unwatch_friend(sender).await;
    if let Err(e) = presence_key::rotate(host, sender).await {
        tracing::warn!(error = %e, "presence key not rotated after peer unfriended us");
    }
    list_record::queued(host, "their removal of us");
    host.publish(SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: sender.to_string(),
    }));
    tracing::info!(from = %sender, "removed by peer (Unfriended)");
    true
}

/// Whether we open the session of a crossing request: exactly one side
/// does, the lower identity, so the two inits do not cross.
fn we_initiate_crossing(host: &dyn FriendHost, peer: &str) -> bool {
    let (Ok(local), Ok(theirs)) = (host.local_party(), hex::decode(peer)) else {
        return false;
    };
    local.owner().as_slice() < theirs.as_slice()
}

/// Both sides sent a request: our pending friend becomes `Accepted`, our
/// half of the handshake runs ([`we_initiate_crossing`]), and their profile is
/// watched.
pub(super) async fn accept_crossing_request(
    host: &dyn FriendHost,
    req: &IncomingFriendRequest<'_>,
) {
    // Stored before anything is sent, so the row that gates the peer's
    // reply is on disk when the reply arrives (plan C7.25), and before the
    // projection (D1). Under the conversation's gate (I1), from our
    // request only (I2): one removed, cancelled or expired meanwhile is
    // left as it is.
    let gate = crate::operations::friend::ParticipantGate::lock(host, req.sender_hex).await;
    let stored = match state::owner(host) {
        Ok(owner) => {
            let pk = req.sender_hex.to_string();
            let name = req.display_name.to_string();
            let profile = Some(req.profile_dht_key.to_string()).filter(|k| !k.is_empty());
            let mailbox = Some(req.mailbox_dht_key.to_string()).filter(|k| !k.is_empty());
            let list = super::super::list_record::list_write(host);
            state::db_call!(host, "store accepted state", move |conn| {
                rekindle_db::repo::friends::changing_list_when(conn, &owner, list, |conn| {
                    let keys = rekindle_db::repo::friends::RecordKeys {
                        profile: profile.as_deref(),
                        mailbox: mailbox.as_deref(),
                    };
                    rekindle_db::repo::friends::accept_with_records(
                        conn,
                        &owner,
                        &pk,
                        Some(&name),
                        keys,
                    )
                    .map(|applied| applied.then_some(()))
                })
            })
            .await
        }
        Err(e) => Err(e),
    };
    match stored {
        Ok(Some(())) => {}
        Ok(None) => {
            tracing::info!(
                "cross-request auto-accept: our request is no longer waiting; not answering"
            );
            return;
        }
        Err(e) => {
            tracing::error!(peer = %req.sender_hex, error = %e,
                "cross-request auto-accept: storing the accepted state failed; not answering");
            return;
        }
    }
    // Our crossing request settled: its reply inbox is released (plan RV2).
    host.sync_reply_inboxes().await;
    state::update(host, req.sender_hex, |f| {
        f.friendship_state = FriendshipState::Accepted;
        f.display_name = req.display_name.to_string();
        if !req.profile_dht_key.is_empty() {
            f.dht_record_key = Some(req.profile_dht_key.to_string());
        }
        if !req.mailbox_dht_key.is_empty() {
            f.mailbox_dht_key = Some(req.mailbox_dht_key.to_string());
        }
    });
    // Their chain, named by their request, now that they are accepted
    // (decision 67 item 2).
    if !crate::operations::dm::stream::adopt_chain(host, req.sender_hex, req.chain_record_key).await
    {
        tracing::error!(peer = %req.sender_hex,
            "cross-request auto-accept: their chain record was not stored; not answering");
        return;
    }
    // Released before our accept is sent: its append takes it per write.
    drop(gate);
    // Exactly one side initiates: the lower identity opens the session with
    // its accept; the higher side's session opens when that arrives. Their
    // request does not prove ours arrived, so only the side whose accept
    // opens the friendship settles its request here (finding 56 corrected,
    // RV2); the higher side's request goes on until it lands, and the
    // peer's accept settles it (`on_friend_accept`).
    if we_initiate_crossing(host, req.sender_hex) {
        state::settle_answered_request(host, req.sender_hex).await;
        // From the peer's prekey record (the profile their request named,
        // stored above; plan E2.4). A failure shows on their row with Retry
        // (B7); it is a first contact, never a session reset.
        crate::operations::prekeys::open_or_fail(host, req.sender_hex, DmTypeId::FriendAccept)
            .await;
    } else {
        tracing::info!(peer = %req.sender_hex, "cross-request: peer initiates — awaiting their accept");
    }
    if !req.profile_dht_key.is_empty() {
        host.watch_friend(req.sender_hex, req.profile_dht_key).await;
    }
    list_record::queued(host, "a cross request");
    host.publish(SubscriptionEvent::Friend(FriendEvent::Accepted {
        peer_key: req.sender_hex.to_string(),
        display_name: Some(req.display_name.to_string()),
    }));
}
