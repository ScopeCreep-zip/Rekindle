//! The Host's calls adapter (plan E4.2, ADR 0020): call policy the Host
//! owns for every frontend, so the desktop and the daemon admit a ring by
//! the same rule.

use std::collections::HashMap;

use parking_lot::Mutex;
use rekindle_transport::operations::friend::ParticipantGate;

use super::friends::HostFriends;
use crate::daemon::dispatch::DaemonContext;

mod ack_permits;
mod acks;
mod admission;
mod controls;
mod incoming;
mod lifecycle;
mod requests;
mod route_wake;
mod storage;

pub(crate) use acks::{attempt as ack_attempt, flush};
pub(crate) use admission::send_allowed;
pub(crate) use incoming::receive;
pub(crate) use lifecycle::HostCalls;
pub(crate) use lifecycle::{restore, run};
pub(crate) use requests::{end, join, start};
pub(crate) use route_wake::run as follow_routes;
pub(in crate::host) use storage::roster_digest;

pub(crate) async fn mute_caller_temp(ctx: &DaemonContext, peer: String, duration_ms: u64) {
    let _peer = ParticipantGate::lock(&HostFriends::of(ctx), &peer).await;
    if duration_ms > 0 {
        ctx.group_rings.ack_permits.revoke_peer(&peer);
    }
    ctx.call_mutes.mute(peer, ctx.clock.now_ms(), duration_ms);
}

/// Callers the user muted for a while (`mute_caller_temp`): the peer's key
/// and the end of its mute, in ms. In memory only and cleared at the lock,
/// so a later session never inherits a mute.
#[derive(Default)]
pub struct CallMutes {
    until: Mutex<HashMap<String, u64>>,
}

impl CallMutes {
    /// Mute `peer` for `duration_ms` from `now_ms`; mutes already over go.
    pub fn mute(&self, peer: String, now_ms: u64, duration_ms: u64) {
        let mut until = self.until.lock();
        until.retain(|_, end| *end > now_ms);
        until.insert(peer, now_ms.saturating_add(duration_ms));
    }

    /// Whether `peer`'s mute still runs at `now_ms`.
    #[must_use]
    pub fn is_muted(&self, peer: &str, now_ms: u64) -> bool {
        self.until.lock().get(peer).is_some_and(|end| *end > now_ms)
    }

    /// Forget every mute (the session ended).
    pub fn clear(&self) {
        self.until.lock().clear();
    }
}

#[cfg(test)]
mod tests;
