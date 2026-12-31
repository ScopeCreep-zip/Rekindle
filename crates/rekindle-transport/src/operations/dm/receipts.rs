//! DM read receipts (plan E2.5, r10): opt-in, reciprocal, one global
//! setting, off by default. Our marker `ReadUpTo{place}` (inside the
//! ratchet, no timestamp) names the newest entry of the peer's stream with
//! nothing unread before it; it goes only to an accepted friend, only
//! while our setting is on, on the delivery receipts' coalescer
//! ([`super::ack`]: the 2–10 s delay, held while Invisible and sent once
//! on leaving it). A received marker raises our entries to `read` in the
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

/// We read something of `peer`'s: hold our marker for the coalescer. It says
/// that all before it was read, so it stands before the first message of
/// theirs that was not, however much after that one was.
///
/// # Errors
/// What was read could not be looked up.
pub(crate) async fn read(host: &dyn FriendHost, peer: &str) -> Result<(), FriendError> {
    if !may_send(host, peer).await {
        return Ok(());
    }
    let owner = state::owner(host)?;
    let pk = peer.to_owned();
    let place = state::db_call!(host, "look up what was read", move |conn| {
        rekindle_db::repo::read_positions::read_through(conn, &owner, &pk)
    })
    .await?;
    if let Some(place) = place {
        ack::hold_read(host, peer, place);
    }
    Ok(())
}

/// `from` read our stream to them through `marker.place`.
pub(crate) async fn on_read_up_to(host: &dyn FriendHost, from: &str, marker: &ReadUpTo) {
    let friendship = friendship(host, from);
    if !allowed(enabled(host).await, friendship) {
        tracing::trace!(from = %from, "ReadUpTo ignored");
        return;
    }
    let outbox = match host.outbox() {
        Ok(outbox) => outbox,
        Err(e) => {
            tracing::debug!(error = %e, "ReadUpTo with no outbox");
            return;
        }
    };
    if let Err(e) = outbox.read_up_to(from, marker.place).await {
        tracing::warn!(from = %from, error = %e, "ReadUpTo not applied");
    }
}

#[cfg(test)]
#[path = "receipts_tests.rs"]
mod tests;
