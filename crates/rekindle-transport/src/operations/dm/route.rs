//! A peer's route, from the one peer-route cache (`PeerRegistry`, plan
//! E2.1) or, when it has none, from the peer's profile record.

use rekindle_records::port::PeerTarget;

use crate::broadcast::{node::TransportNode, peer_registry::PeerRegistry};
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
/// ([`TransportNode::import_route`]); a blob that does not import is the peer's no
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

pub(super) async fn fetch_profile(
    host: &dyn FriendHost,
    peer: &str,
    retained_profile: Option<&str>,
) -> Option<Vec<u8>> {
    let node = host.node().ok()?;
    let previous = cached(&node, peer);
    let (record, blob, seq) = read_profile_route_using(host, &node, peer, retained_profile).await?;
    let peers = node.peers();
    let mut registry = peers.write();
    let current = registry.get_route(peer);
    // A publication or authenticated route learned while the read was in flight wins.
    if current != previous.as_deref() {
        return current.map(<[u8]>::to_vec);
    }
    apply_publication(&node, &mut registry, peer, &record, seq, &blob)?;
    (!blob.is_empty()).then_some(blob)
}

/// Apply a versioned profile watch value. Returns whether an accepted
/// publication replaced the held blob, or withdrew it.
pub fn cache_profile_publication(
    node: &TransportNode,
    peer: &str,
    record: &str,
    seq: u32,
    blob: &[u8],
) -> Option<bool> {
    apply_publication(node, &mut node.peers().write(), peer, record, seq, blob)
}

fn apply_publication(
    node: &TransportNode,
    registry: &mut PeerRegistry,
    peer: &str,
    record: &str,
    seq: u32,
    blob: &[u8],
) -> Option<bool> {
    // The watermark and the corresponding blob are updated while holding
    // the peer registry lock, regardless of how the publication reached us.
    if node.liveness().observe(peer, record, seq) == rekindle_route::liveness::Fetched::Stale {
        return None;
    }
    let current = registry.get_route(peer);
    if blob.is_empty() {
        let changed = current.is_some();
        registry.invalidate_route(peer);
        return Some(changed);
    }
    let changed = current != Some(blob);
    registry.cache_route(peer, blob.to_vec());
    Some(changed)
}

/// The profile record a peer's route is published on: a friend's, else
/// the roster's for a group member who is not our friend (plan E2.6).
async fn profile_key(host: &dyn FriendHost, peer: &str) -> Option<String> {
    match state::friend(host, peer).and_then(|f| f.dht_record_key) {
        Some(key) => Some(key),
        None => crate::operations::group_dm::member_profile(host, peer).await,
    }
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
