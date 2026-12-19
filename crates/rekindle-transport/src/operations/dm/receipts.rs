//! DM read receipts (plan E2.5, r10): opt-in, reciprocal, one global
//! setting, off by default. Our marker `ReadUpTo{stream_seq}` (inside the
//! ratchet, no timestamp) names the newest entry of the peer's stream that
//! our focused window rendered; it goes only to an accepted friend, only
//! while our setting is on, on the delivery receipts' coalescer
//! ([`super::ack`]: the 2–10 s delay, held while Invisible and sent once
//! on leaving it). It leaves as a control row of our DM chain
//! ([`super::friend_control`]), so a lost hint is read from the chain.
//! The gate runs again just before its append ([`leaves`]). A received marker raises our entries to `read` in the
//! outbox, and is ignored, never stored, while our own setting is off
//! (Signal `ReceiptMessageProcessor.kt:77-80`, Session
//! `accountManager.ts:185-186`). The setting itself never goes on the
//! wire. Community channels carry no marker.

use rekindle_codec::capnp_codec::direct::ReadUpTo;
use rekindle_types::friend::FriendshipState;

use super::ack;
use crate::operations::friend::{state, FriendError, FriendHost};

/// Our receipts setting (`Preferences.read_receipts_enabled`); off when it
/// cannot be read.
async fn enabled(host: &dyn FriendHost) -> bool {
    let Ok(owner) = state::owner(host) else {
        return false;
    };
    let read = state::db_call!(host, "read the receipts setting", move |conn| {
        rekindle_db::repo::preferences::load(conn, &owner)
    })
    .await;
    match read {
        Ok(prefs) => prefs.read_receipts_enabled,
        Err(e) => {
            tracing::debug!(error = %e, "receipts setting unread: receipts off");
            false
        }
    }
}

/// The policy on both directions: our setting is on and the peer is an
/// accepted friend (never pending, blocked or unknown).
fn allowed(setting_on: bool, friendship: Option<FriendshipState>) -> bool {
    setting_on && friendship == Some(FriendshipState::Accepted)
}

fn friendship(host: &dyn FriendHost, peer: &str) -> Option<FriendshipState> {
    state::friend(host, peer).map(|f| f.friendship_state)
}

/// Whether a marker may go to `peer` now.
pub(crate) async fn may_send(host: &dyn FriendHost, peer: &str) -> bool {
    let friendship = friendship(host, peer);
    allowed(enabled(host).await, friendship)
}

/// Our marker to `peer` at `position` is about to be appended to our
/// chain (its row's attempt): whether it may. The setting, the friendship
/// and Invisible may each have changed while the row waited. A marker that
/// may not go is dropped, never deferred, since a deferred row would hold
/// the ordered `dm` stream back. One dropped while Invisible puts its
/// position back on the coalescer, which holds it and sends it on leaving
/// Invisible; one dropped for the setting or the friendship is gone.
pub(crate) async fn leaves(host: &dyn FriendHost, peer: &str, position: u64) -> bool {
    if !may_send(host, peer).await {
        tracing::debug!("read marker dropped at its attempt: no longer permitted");
        return false;
    }
    if host.invisible() {
        tracing::debug!("read marker dropped at its attempt while Invisible: position held");
        ack::hold_read(host, peer, position);
        return false;
    }
    true
}

/// Our focused window rendered `peer`'s message `message_id`: hold our
/// marker at its stream seq for the coalescer.
///
/// # Errors
/// The message's seq could not be read.
pub(crate) async fn rendered(
    host: &dyn FriendHost,
    peer: &str,
    message_id: &str,
) -> Result<(), FriendError> {
    if !may_send(host, peer).await {
        return Ok(());
    }
    let owner = state::owner(host)?;
    let (pk, mid) = (peer.to_owned(), message_id.to_owned());
    let seq = state::db_call!(host, "read the rendered message's seq", move |conn| {
        rekindle_db::repo::messages::received_stream_seq(conn, &owner, &pk, &mid)
    })
    .await?;
    if let Some(seq) = seq.and_then(|s| u64::try_from(s).ok()) {
        ack::hold_read(host, peer, seq);
    }
    Ok(())
}

/// `from` read our stream to them through `marker.stream_seq`; `false`
/// only when the store failed (the marker is kept for the replay). A
/// marker ignored while our setting is off still counts as applied: it is
/// an entry of their chain all the same.
pub(crate) async fn on_read_up_to(host: &dyn FriendHost, from: &str, marker: &ReadUpTo) -> bool {
    let friendship = friendship(host, from);
    if !allowed(enabled(host).await, friendship) {
        tracing::trace!(from = %from, "ReadUpTo ignored");
        return true;
    }
    let Ok(up_to) = i64::try_from(marker.stream_seq) else {
        return true;
    };
    let outbox = match host.outbox() {
        Ok(outbox) => outbox,
        Err(e) => {
            tracing::debug!(error = %e, "ReadUpTo with no outbox");
            return true;
        }
    };
    match outbox.read_up_to(from, up_to).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(from = %from, error = %e, "ReadUpTo not applied");
            false
        }
    }
}

#[cfg(test)]
#[path = "receipts_tests.rs"]
mod tests;
