//! Removing a friend: they are told (`Unfriended`, an outbox row that waits
//! for their `UnfriendedAck`), the row stays `Removing` while that row is
//! unsettled, and the outbox's settle event forgets them (plan E2.5). Our
//! chain record's writer goes at the removal (decision 67 item 2), and
//! nothing is written to their chain after it: the removal commits under
//! the chain's gate ([`ParticipantGate`]), so an append already writing
//! finishes first, and one after it finds the conversation ended and
//! writes nothing (defect 53), as the removal fails what is queued to
//! them. A
//! friend we hold no session with cannot be told, since no frame can be
//! made for them: they are forgotten here, with no `Unfriended` (live A/B
//! finding 69).

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_types::friend::FriendshipState;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::error::FriendError;
use super::host::FriendHost;
use super::ParticipantGate;
use super::{list_record, presence_key, state};
use crate::operations::dm;

/// Remove `public_key` as a friend.
///
/// # Errors
/// The removal could not be stored.
pub async fn remove(host: &dyn FriendHost, public_key: &str) -> Result<(), FriendError> {
    // The conversation's gate before anything is read (I1): their removal
    // of us, a block or a re-add lands wholly before or after this one.
    let gate = ParticipantGate::lock(host, public_key).await;
    host.revoke_ring_acks(public_key);
    if !has_session(host, public_key).await? {
        return forget_untold(host, gate).await;
    }
    // The state and the `Unfriended` row are one transaction (plan audit
    // D-1): the row keeps the friend's routing information until it
    // settles, across a restart too.
    let payload = dm::handshake::payload(host, public_key, &DirectBody::Unfriended).await?;
    // Our pending messages to them fail in the same transaction; only a
    // friendship that goes on is removed (I2).
    let failed = host
        .outbox()?
        .enqueue_removal(
            public_key,
            dm::handshake::unfriended_client_id(public_key),
            payload,
            list_record::list_write(host),
        )
        .await?
        .ok_or_else(super::outcome::not_a_friend)?;
    host.forget_participant_writer(&gate);
    drop(gate);
    host.audit(
        rekindle_audit::AuditKind::FriendRemoved,
        serde_json::json!({ "peer_public_key": public_key }),
    )
    .await;
    state::update(host, public_key, |f| {
        f.friendship_state = FriendshipState::Removing;
        // The friendship ended: so did our name for them (finding 79).
        f.nickname = None;
    });
    state::echo_failed(host, public_key, failed, "the friend was removed");
    host.publish(SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: public_key.to_string(),
    }));
    tracing::info!(public_key = %public_key, "friend removed");

    cleanup(host, public_key);
    // Their copy of our presence key opens nothing written from here on.
    presence_key::rotate(host, public_key).await
}

/// Whether we hold a session a frame to `public_key` can be made under.
async fn has_session(host: &dyn FriendHost, public_key: &str) -> Result<bool, FriendError> {
    let owner = host.local_party()?.owner();
    let peer = dm::frame::peer_address(public_key)?;
    rekindle_db::ratchet::has_session(&host.db()?, &owner, &peer)
        .await
        .map_err(|e| dm::frame::ratchet_error(public_key, e))
}

/// Remove `public_key`, whom no frame can reach (we hold no session with
/// them): their row and request go at once, nothing queued to them stays,
/// and nobody is told.
async fn forget_untold(host: &dyn FriendHost, gate: ParticipantGate) -> Result<(), FriendError> {
    let public_key = gate.peer().to_string();
    let public_key = public_key.as_str();
    let (owner, peer) = (state::owner(host)?, public_key.to_string());
    let list = super::list_record::list_write(host);
    let failed = state::db_call!(host, "forget a friend with no session", move |conn| {
        rekindle_db::repo::friends::changing_list_when(conn, &owner, list, |conn| {
            rekindle_db::repo::friends::forget(conn, &owner, &peer)
        })
    })
    .await?
    .ok_or_else(super::outcome::not_a_friend)?;
    host.forget_participant_writer(&gate);
    drop(gate);
    state::echo_failed(host, public_key, failed, "the friend was removed");
    state::take(host, public_key);
    host.audit(
        rekindle_audit::AuditKind::FriendRemoved,
        serde_json::json!({ "peer_public_key": public_key }),
    )
    .await;
    host.publish(SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: public_key.to_string(),
    }));
    tracing::info!(public_key = %public_key, "friend with no session removed, untold");
    cleanup(host, public_key);
    presence_key::rotate(host, public_key).await
}

/// Stop watching the removed `public_key` and publish the friend list
/// without them, off the caller's path. (Their `Unfriended` goes by route,
/// never on the chain.)
fn cleanup(host: &dyn FriendHost, public_key: &str) {
    dm::read_replay::forget(host, public_key);
    let owned = host.owned();
    let peer = public_key.to_string();
    host.scope()
        .spawn_or_drop("friend removal cleanup", async move {
            let host = owned.as_ref();
            host.unwatch_friend(&peer).await;
            list_record::queued(host, "a removal");
        });
}

/// Forget the friends we removed once no send to them is unsettled (their
/// `Unfriended` row was acknowledged or failed at its deadline; run from
/// the outbox's settle event): their rows,
/// their projection entries and their sessions, in one transaction. A
/// removal that spans a restart still ends.
///
/// # Errors
/// The removed rows could not be read or deleted.
pub async fn forget_removed(host: &dyn FriendHost) -> Result<(), FriendError> {
    let owner = state::owner(host)?;
    let forgotten = state::db_call!(host, "forget removed friends", move |conn| {
        rekindle_db::repo::friends::forget_removed(conn, &owner)
    })
    .await?;
    for public_key in forgotten {
        state::take(host, &public_key);
        // Forgotten at the removal already; again here, only if they were
        // not added again since, for a vault that was locked then.
        super::forget_ended(host, &public_key).await;
        tracing::debug!(public_key = %public_key, "forgot removed friend");
    }
    Ok(())
}
