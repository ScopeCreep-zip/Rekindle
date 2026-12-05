//! A peer's route, from the one peer-route cache (`PeerRegistry`, plan
//! E2.1) or, when it has none, from the peer's profile record.

use rekindle_records::port::PeerTarget;
use rekindle_route::dead_routes::DeadRouteVerdict;

use crate::broadcast::node::TransportNode;
use crate::liveness::dead::Probed;
use crate::operations::friend::{state, FriendHost};

/// The peer's cached route blob while it is fresh; a stale one is dropped.
#[must_use]
pub fn cached(node: &TransportNode, peer: &str) -> Option<Vec<u8>> {
    let peers = node.peers();
    let mut registry = peers.write();
    if let Some(blob) = registry.get_route(peer) {
        return Some(blob.to_vec());
    }
    registry.invalidate_route(peer);
    None
}

/// Cache a peer's route blob (from a request, an accept, an invite, their
/// profile or a relay).
pub fn cache(node: &TransportNode, peer: &str, blob: Vec<u8>) {
    node.peers().write().cache_route(peer, blob);
}

/// Forget a peer's cached route blob.
pub fn invalidate(node: &TransportNode, peer: &str) {
    node.peers().write().invalidate_route(peer);
}

/// Forget a peer's cached route only while it is still `blob` (the one
/// that failed); one cached since stays (live finding CR2).
pub fn invalidate_blob(node: &TransportNode, peer: &str, blob: &[u8]) {
    node.peers().write().invalidate_route_blob(peer, blob);
}

/// Import `blob` through the node's one importer
/// ([`TransportNode::import_route`], which refuses a blob Veilid declared
/// dead, plan RV1g B1); a blob that does not import is the peer's no
/// longer, so it is forgotten (that blob only).
pub(crate) fn import(node: &TransportNode, peer: &str, blob: &[u8]) -> Option<PeerTarget> {
    match node.import_route(blob) {
        Ok(target) => {
            crate::route_trace::imported(peer, &target, blob);
            Some(target)
        }
        Err(e) => {
            tracing::debug!(to = %peer, error = %e, blob_len = blob.len(),
                "route import failed — invalidating cached route");
            invalidate_blob(node, peer, blob);
            None
        }
    }
}

/// The peer's imported cached route, if they have a fresh one.
pub(crate) fn cached_target(node: &TransportNode, peer: &str) -> Option<PeerTarget> {
    cached_route(node, peer).map(|(_, target)| target)
}

/// The peer's cached blob and its import, if they have a fresh one.
pub(crate) fn cached_route(node: &TransportNode, peer: &str) -> Option<(Vec<u8>, PeerTarget)> {
    let blob = cached(node, peer)?;
    let target = import(node, peer, &blob)?;
    Some((blob, target))
}

/// Re-resolve and cache a route from the peer's profile (subkey 6).
/// A published blob still held dead needs a successful probe first.
pub async fn fetch_from_profile(host: &dyn FriendHost, peer: &str) -> Option<Vec<u8>> {
    fetch_profile(host, peer, None).await
}

/// Re-resolve using the signed roster key retained by a departure row.
pub(super) async fn fetch_from_profile_key(
    host: &dyn FriendHost,
    peer: &str,
    profile_key: &str,
) -> Option<Vec<u8>> {
    fetch_profile(host, peer, Some(profile_key)).await
}

async fn fetch_profile(
    host: &dyn FriendHost,
    peer: &str,
    retained_profile: Option<&str>,
) -> Option<Vec<u8>> {
    let node = host.node().ok()?;
    refresh_profile(host, &node, peer, retained_profile, |blob| {
        schedule_probe(host, &node, peer, retained_profile, blob);
    })
    .await
}

async fn refresh_profile(
    host: &dyn FriendHost,
    node: &TransportNode,
    peer: &str,
    retained_profile: Option<&str>,
    on_held: impl FnOnce(&[u8]) + Send,
) -> Option<Vec<u8>> {
    let (record, blob, seq) = read_profile_route_using(host, node, peer, retained_profile).await?;
    let live = node.liveness();
    match live.route_read_on(&record, &blob, u64::from(seq)) {
        DeadRouteVerdict::Held => {
            on_held(&blob);
            tracing::debug!(peer = %peer, "profile route was declared dead; not using it");
            return None;
        }
        DeadRouteVerdict::Probe => {
            // RH1r-c S2/S3: the re-read claims one probe per gap. Only a
            // probe can re-import a held blob; keep the frame off it
            // until it answers. A route learned during the probe wins.
            let previous = cached(node, peer);
            let result = node.probe_route(&blob).await;
            let peers = node.peers();
            let mut registry = peers.write();
            if let Some(current) = registry.get_route(peer).filter(|current| {
                *current != blob.as_slice() && Some(*current) != previous.as_deref()
            }) {
                return Some(current.to_vec());
            }
            if result != Probed::Answered {
                tracing::debug!(peer = %peer, ?result, "profile route did not prove delivery");
                return None;
            }
            registry.cache_route(peer, blob.clone());
            return Some(blob);
        }
        DeadRouteVerdict::NotDead | DeadRouteVerdict::Cleared => {
            if live.failure_cached(peer, &blob) {
                tracing::debug!(peer = %peer, "profile route is the one we suspect; not using it");
                return None;
            }
        }
    }
    cache(node, peer, blob.clone());
    tracing::debug!(peer = %peer, "fetched fresh route blob from DHT inline");
    Some(blob)
}

/// A send can back off past the probe gap. Schedule one re-read for the
/// dead blob, in the unlock scope, and wake waiting rows if it recovers.
fn schedule_probe(
    host: &dyn FriendHost,
    node: &TransportNode,
    peer: &str,
    retained_profile: Option<&str>,
    blob: &[u8],
) {
    let Some(at) = node.liveness().schedule_route_probe(blob) else {
        return;
    };
    let owned = host.owned();
    let peer = peer.to_owned();
    let retained_profile = retained_profile.map(str::to_owned);
    let blob = blob.to_vec();
    host.scope()
        .spawn_or_drop("re-test dead peer route", async move {
            tokio::time::sleep_until(at).await;
            let Ok(node) = owned.node() else {
                return;
            };
            if node.liveness().route_declared_dead(&blob)
                && refresh_profile(
                    owned.as_ref(),
                    &node,
                    &peer,
                    retained_profile.as_deref(),
                    |_| {},
                )
                .await
                .is_some()
            {
                reachable_again(
                    owned.as_ref(),
                    &peer,
                    "their published route proved delivery",
                );
            }
        });
}

/// The profile record a peer's route is published on: a friend's, else
/// the roster's for a group member who is not our friend (plan E2.6).
async fn profile_key(host: &dyn FriendHost, peer: &str) -> Option<String> {
    match state::friend(host, peer).and_then(|f| f.dht_record_key) {
        Some(key) => Some(key),
        None => crate::operations::group_dm::member_profile(host, peer).await,
    }
}

/// The publishing record key, its route blob and the subkey's seq, read
/// from the network without updating the peer-route cache.
pub(crate) async fn read_profile_route(
    host: &dyn FriendHost,
    peer: &str,
) -> Option<(String, Vec<u8>, u32)> {
    let node = host.node().ok()?;
    read_profile_route_using(host, &node, peer, None).await
}

async fn read_profile_route_using(
    host: &dyn FriendHost,
    node: &TransportNode,
    peer: &str,
    retained_profile: Option<&str>,
) -> Option<(String, Vec<u8>, u32)> {
    let profile_key = match retained_profile {
        Some(profile) => profile.to_owned(),
        None => profile_key(host, peer).await?,
    };
    let records = node.require_records().ok()?;
    rekindle_protocol::dht::profile::read_profile_subkey_seq(
        records.as_ref(),
        &profile_key,
        rekindle_protocol::dht::profile::SUBKEY_ROUTE_BLOB,
    )
    .await
    .ok()?
    .filter(|(blob, _)| !blob.is_empty())
    .map(|(blob, seq)| (profile_key, blob, seq))
}

/// Read the friend's current route from their mailbox record and cache it.
pub async fn fetch_from_mailbox(host: &dyn FriendHost, peer: &str) -> Option<Vec<u8>> {
    let mailbox_key = state::friend(host, peer)?.mailbox_dht_key?;
    let node = host.node().ok()?;
    let records = node.require_records().ok()?;
    match rekindle_protocol::dht::mailbox::read_peer_mailbox_route(records.as_ref(), &mailbox_key)
        .await
    {
        Ok(Some(blob)) if !blob.is_empty() => {
            cache(&node, peer, blob.clone());
            Some(blob)
        }
        Ok(_) => None,
        Err(error) => {
            tracing::trace!(to = %peer, %error, "failed to read mailbox");
            None
        }
    }
}

/// `peer` is reachable again (a new route on their watched profile, or
/// their accept opened our session): our rows to them that wait out a
/// backoff are attempted now, not at their next due time (live finding
/// L-FR2; the event drives it, no poll, D4). On the session scope, for a
/// caller inside an apply or a watch callback.
pub fn reachable_again(host: &dyn FriendHost, peer: &str, why: &'static str) {
    let Ok(outbox) = host.outbox() else {
        return;
    };
    let peer = peer.to_string();
    host.scope()
        .spawn_or_drop("bring a peer's rows forward", async move {
            match outbox.bring_forward(&peer).await {
                Ok(moved) => tracing::debug!(moved, why, "waiting rows brought forward"),
                Err(e) => tracing::warn!(error = %e, why, "waiting rows not brought forward"),
            }
        });
}

#[cfg(test)]
#[path = "route_tests.rs"]
mod tests;
