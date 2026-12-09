//! Route publication refreshes and authenticated reachability for 1:1 traffic.

use rekindle_codec::capnp_codec::direct::DmTypeId;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};

use super::route;
use crate::operations::friend::FriendHost;

/// Whether a send of `kind` is answered by the peer (a `DmAck`, a reply or
/// a receipt), so its silence counts against their route (S1): not an ack
/// itself, nor an ephemeral frame.
fn expects_answer(kind: DmTypeId) -> bool {
    kind != DmTypeId::DmAck && !kind.is_ephemeral()
}

/// Refresh a peer's publication after unanswered hints without delaying dispatch.
pub(crate) fn before_hints(host: &dyn FriendHost, to: &str) {
    let Ok(node) = host.node() else { return };
    if let Some(unreachable) = node.liveness().begin_round(to) {
        if unreachable {
            reachability(host, to, false);
        }
        refresh_in_background(host, to, Refresh::Suspected);
    }
}

pub(super) enum Refresh {
    Suspected,
    Missing,
    Failed(Vec<u8>),
}

/// Share the existing single-flight and pacing with inline route resolution.
pub(super) fn refresh_in_background(host: &dyn FriendHost, to: &str, reason: Refresh) {
    let owned = host.owned();
    let to = to.to_owned();
    host.scope()
        .spawn_or_drop("refresh peer publication", async move {
            let Ok(node) = owned.node() else { return };
            let outcome = node
                .liveness()
                .resolve(&to, false, || async {
                    route::fetch_from_profile(owned.as_ref(), &to)
                        .await
                        .is_some_and(
                            |fresh| !matches!(&reason, Refresh::Failed(blob) if *blob == fresh),
                        )
                })
                .await;
            if matches!(reason, Refresh::Missing)
                && matches!(outcome, crate::liveness::resolve::Resolve::Led(false))
            {
                crate::operations::relay::probe_friends_for_status(owned.as_ref(), &to).await;
            }
        });
}

/// A send of `kind` to `to` left over the fast path.
pub(crate) fn sent(host: &dyn FriendHost, to: &str, kind: DmTypeId) {
    if let (true, Ok(node)) = (expects_answer(kind), host.node()) {
        node.liveness().sent(to);
    }
}

/// An authenticated frame from `peer` arrived (S5).
pub(crate) fn heard(host: &dyn FriendHost, peer: &str) {
    if let Ok(node) = host.node() {
        if node.liveness().heard(peer) {
            reachability(host, peer, true);
        }
    }
}

fn reachability(host: &dyn FriendHost, peer: &str, reachable: bool) {
    tracing::info!(peer = %peer, reachable, "peer route reachability changed");
    host.publish(SubscriptionEvent::Friend(FriendEvent::Reachability {
        peer_key: peer.to_string(),
        reachable,
    }));
}
