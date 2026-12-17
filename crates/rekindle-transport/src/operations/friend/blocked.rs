//! Blocking: a blocked identity is no friend, no request and no message of
//! theirs reaches us, and our profile moves so their copy of its key is
//! dead.

use rekindle_types::dto::friends::BlockedUser;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::error::FriendError;
use super::host::FriendHost;
use super::{presence_key, rotate, state};
use crate::operations::dm;

/// Whether `public_key` is blocked.
///
/// # Errors
/// The block list could not be read.
pub async fn is_blocked(host: &dyn FriendHost, public_key: &str) -> Result<bool, FriendError> {
    let owner = state::owner(host)?;
    let pk = public_key.to_string();
    state::db_call!(host, "read block list", move |conn| {
        rekindle_db::repo::blocked::is_blocked(conn, &owner, &pk)
    })
    .await
}

/// Block `public_key`: the friend and any request of theirs go, nothing
/// stays queued to them, their watch and route and session end, and our
/// profile moves to a new key.
///
/// # Errors
/// The block could not be stored, or the profile not moved.
pub async fn block(host: &dyn FriendHost, public_key: &str) -> Result<(), FriendError> {
    state::require_public_key(public_key)?;
    let owner = state::owner(host)?;
    let now = host.clock().now_ms_i64();
    let name = state::known_name(host, &owner, public_key).await?;
    let pk = public_key.to_string();
    // The friend, their request, their queue (each row failed onto its
    // echo, so a message shows failed rather than vanishing), the sessions
    // and the block: one transaction (plan audit D-1).
    let list = super::list_record::list_write(host);
    // Under our chain's gate, as a removal (defect 53): an append already
    // writing to them finishes first, and none writes after the block.
    let gate = super::ParticipantGate::lock(host, public_key).await;
    let owned = host.owned();
    let failed = state::db_call!(host, "block user", move |conn| {
        rekindle_db::repo::friends::changing_list(conn, &owner, list, |conn| {
            let failed = rekindle_db::repo::friends::block(conn, &owner, &pk, &name, now)?;
            owned.revoke_ring_acks(&pk);
            Ok(failed)
        })
    })
    .await?;
    // Their row went with the block: so does our chain to them.
    host.forget_participant_writer(&gate);
    drop(gate);
    state::echo_failed(host, public_key, failed, "the user was blocked");

    state::take(host, public_key);
    dm::read_replay::forget(host, public_key);
    super::list_record::queued(host, "a block");
    if let Ok(node) = host.node() {
        dm::route::invalidate(&node, public_key);
    }
    // Watching the presence of someone the user cut off is the worse half
    // of not blocking at all.
    host.unwatch_friend(public_key).await;
    rotate::rotate_profile_key(host).await?;
    presence_key::rotate(host, public_key).await?;
    host.publish(SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: public_key.to_string(),
    }));
    host.publish(SubscriptionEvent::Friend(FriendEvent::BlockChanged {
        peer_key: public_key.to_string(),
        blocked: true,
    }));
    // Every group we share drops them and our key rotates (plan E2.6).
    if let Err(e) = crate::operations::group_dm::on_blocked(host, public_key).await {
        tracing::warn!(public_key = %public_key, error = %e, "group key rotation after a block incomplete");
    }
    tracing::info!(public_key = %public_key, "user blocked and profile key rotated");
    Ok(())
}

/// Unblock `public_key`.
///
/// # Errors
/// `NotFound` when they were not blocked.
pub async fn unblock(host: &dyn FriendHost, public_key: &str) -> Result<(), FriendError> {
    let owner = state::owner(host)?;
    let pk = public_key.to_string();
    let removed = state::db_call!(host, "unblock user", move |conn| {
        rekindle_db::repo::blocked::delete(conn, &owner, &pk)
    })
    .await?;
    if !removed {
        return Err(FriendError::NotFound(format!(
            "{public_key} is not blocked"
        )));
    }
    host.publish(SubscriptionEvent::Friend(FriendEvent::BlockChanged {
        peer_key: public_key.to_string(),
        blocked: false,
    }));
    tracing::info!(public_key = %public_key, "user unblocked");
    Ok(())
}

/// Everyone we blocked, most recent first.
///
/// # Errors
/// The block list could not be read.
pub async fn list(host: &dyn FriendHost) -> Result<Vec<BlockedUser>, FriendError> {
    let owner = state::owner(host)?;
    let rows = state::db_call!(host, "read block list", move |conn| {
        rekindle_db::repo::blocked::list(conn, &owner)
    })
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| BlockedUser {
            public_key: row.public_key,
            display_name: row.display_name,
            blocked_at: row.blocked_at,
        })
        .collect())
}
