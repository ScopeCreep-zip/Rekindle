//! Removing a friend: they are told (`Unfriended`, an outbox row that waits
//! for their `UnfriendedAck`), the row stays `Removing` while that row is
//! unsettled, and the outbox's settle event forgets them (plan E2.5). Our
//! chain record's writer goes at the removal (decision 67 item 2), and no
//! record is made for them after it: an entry handed to the chain before
//! the removal and appended after it finds no writer and fails, as the
//! removal fails what is queued to them. A
//! friend we hold no session with cannot be told, since no frame can be
//! made for them: they are forgotten here, with no `Unfriended` (live A/B
//! finding 69).

use rekindle_codec::capnp_codec::direct::DirectBody;
use rekindle_types::friend::FriendshipState;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::error::FriendError;
use super::host::FriendHost;
use super::{list_record, presence_key, state};
use crate::operations::dm;

/// Remove `public_key` as a friend.
///
/// # Errors
/// The removal could not be stored.
pub async fn remove(host: &dyn FriendHost, public_key: &str) -> Result<(), FriendError> {
    if !has_session(host, public_key).await? {
        return forget_untold(host, public_key).await;
    }
    // The state and the `Unfriended` row are one transaction (plan audit
    // D-1): the row keeps the friend's routing information until it
    // settles, across a restart too.
    let payload = dm::handshake::payload(host, public_key, &DirectBody::Unfriended).await?;
    // Our pending messages to them fail in the same transaction.
    let failed = host
        .outbox()?
        .enqueue_removal(
            public_key,
            dm::handshake::unfriended_client_id(public_key),
            payload,
            list_record::list_write(host),
        )
        .await?;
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
async fn forget_untold(host: &dyn FriendHost, public_key: &str) -> Result<(), FriendError> {
    let (owner, peer) = (state::owner(host)?, public_key.to_string());
    let list = super::list_record::list_write(host);
    let failed = state::db_call!(host, "forget a friend with no session", move |conn| {
        rekindle_db::repo::friends::changing_list(conn, &owner, list, |conn| {
            rekindle_db::repo::friends::forget(conn, &owner, &peer)
        })
    })
    .await?;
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

/// Forget our chain record's writer for the removed `public_key` (their
/// `Unfriended` goes by route, never on the chain), then stop watching
/// them and publish the friend list without them, off the caller's path.
fn cleanup(host: &dyn FriendHost, public_key: &str) {
    host.forget_participant_writer(public_key);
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
        // Forgotten at the removal already; again here for a removal
        // that a restart cut short before its cleanup ran.
        host.forget_participant_writer(&public_key);
        tracing::debug!(public_key = %public_key, "forgot removed friend");
    }
    Ok(())
}
