//! Ring work and DMs waiting for a route are attempted when one is
//! installed or an evicted one is re-admitted.

use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio_util::sync::CancellationToken;

use rekindle_transport::operations::friend::FriendHost;

use crate::host::adapters::friends::HostFriends;

/// Follow the node's route installs: the signaling work addressed to the
/// peer whose route changed is brought forward and the outbox woken, so a
/// ring attempt deferred for want of a route waits for the route, not for
/// its backoff.
pub(crate) async fn run(host: HostFriends, mut updates: Receiver<String>, stop: CancellationToken) {
    loop {
        let peer = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            update = updates.recv() => match update {
                Ok(peer) => peer,
                Err(RecvError::Lagged(_)) => {
                    host.ctx().outbox.wake_signaling();
                    continue;
                }
                Err(RecvError::Closed) => return,
            },
        };
        // The peer's DM rows deferred for want of a route go now, not at
        // their backoff (defect 171: a probe's answer re-admitting an
        // evicted route, or a new route, ends the wait).
        if let Ok(outbox) = host.outbox() {
            match outbox.bring_forward(&peer).await {
                Ok(0) => {}
                Ok(moved) => {
                    tracing::debug!(operation = "dm route", outcome = "installed", moved);
                }
                Err(error) => {
                    tracing::debug!(operation = "dm route", %error, "rows not brought forward");
                }
            }
        }
        let (Ok(owner), Ok(db)) = (host.ctx().require_owner(), host.db()) else {
            continue;
        };
        let now = host.clock().now_ms_i64();
        let moved = db
            .call(move |conn| {
                rekindle_db::repo::outbox::signaling::bring_forward(conn, &owner, &peer, now)
            })
            .await
            .unwrap_or_default();
        if moved > 0 {
            tracing::debug!(operation = "ring route", outcome = "installed", moved);
            host.ctx().outbox.wake_signaling();
        }
    }
}
