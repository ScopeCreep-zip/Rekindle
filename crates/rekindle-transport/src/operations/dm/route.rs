//! A peer's route, from the one peer-route cache (`PeerRegistry`, plan
//! E2.1) or, when it has none, from the peer's profile record.

use rekindle_records::port::PeerTarget;
use rekindle_utils::log_scrub::tag;

use crate::broadcast::node::TransportNode;
use crate::operations::friend::{state, FriendHost};

/// The peer's cached route blob while it is fresh and not awaiting a read
/// of their profile (an evicted one a read named again included, see
/// [`answered_route`]); a stale one is dropped.
#[must_use]
pub fn cached(node: &TransportNode, peer: &str) -> Option<Vec<u8>> {
    let peers = node.peers();
    let mut registry = peers.write();
    if let Some(blob) = registry.get_route(peer) {
        return Some(blob.to_vec());
    }
    registry.drop_stale_route(peer);
    None
}

/// Cache a peer's route blob (from a request, an accept, an invite, their
/// profile or a relay).
pub fn cache(node: &TransportNode, peer: &str, blob: Vec<u8>) {
    node.peers().write().cache_route(peer, blob);
}

/// The peer's held route blob while it is fresh, whether or not it awaits
/// a read of their profile (a stale one is dropped, as [`cached`]), and
/// the route generation after that, read under one lock: what a probe
/// decided on this route compares against when it answers
/// ([`cache_if_unchanged`]).
#[must_use]
pub fn cached_at(node: &TransportNode, peer: &str) -> (Option<Vec<u8>>, u64) {
    let peers = node.peers();
    let mut registry = peers.write();
    let held = registry.held_route(peer).map(<[u8]>::to_vec);
    if held.is_none() {
        registry.drop_stale_route(peer);
    }
    (held, registry.route_generation(peer))
}

/// Cache `blob` as the peer's route only while its route generation is
/// still `generation`, the one read when a probe of `blob` began; whether
/// it did. A probe answering late after the cached route changed (a newer
/// blob, a withdrawal, an invalidation) leaves the change in place
/// (review of cut 1, finding 4). One write lock checks and writes.
pub fn cache_if_unchanged(
    node: &TransportNode,
    peer: &str,
    blob: Vec<u8>,
    generation: u64,
) -> bool {
    let peers = node.peers();
    let mut registry = peers.write();
    let unchanged = registry.route_generation(peer) == generation;
    if unchanged {
        registry.cache_route(peer, blob);
    }
    unchanged
}

/// An answer over `blob` (a probe's, a ring call's) decided at route
/// `generation` proved it delivers: it is the peer's cached route again,
/// an evicted import re-admitted ([`PeerRegistry::readmit`]), only while
/// the route is unchanged since; whether it was.
///
/// [`PeerRegistry::readmit`]: crate::broadcast::peer_registry::PeerRegistry::readmit
pub fn readmit_if_unchanged(
    node: &TransportNode,
    peer: &str,
    blob: Vec<u8>,
    generation: u64,
) -> bool {
    let peers = node.peers();
    let mut registry = peers.write();
    let unchanged = registry.route_generation(peer) == generation;
    if unchanged {
        registry.readmit(peer, blob);
    }
    unchanged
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
/// ([`TransportNode::import_route`]); a blob that does not import is the
/// peer's no longer, so it is forgotten (that blob only).
pub(crate) fn import(node: &TransportNode, peer: &str, blob: &[u8]) -> Option<PeerTarget> {
    match node.import_route(blob) {
        Ok(target) => {
            if node.peers().write().first_import(peer, blob) {
                crate::route_trace::imported(peer, &target, blob);
            }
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

/// The peer's cached blob and its import, if they have a fresh one.
pub(crate) fn cached_route(node: &TransportNode, peer: &str) -> Option<(Vec<u8>, PeerTarget)> {
    let blob = cached(node, peer)?;
    let target = import(node, peer, &blob)?;
    Some((blob, target))
}

/// [`cached_route`], but never an evicted blob before an answer over it
/// re-admits it ([`PeerRegistry::answered_route`]): an outbox row's and a
/// ring's lookup (defect 171).
///
/// [`PeerRegistry::answered_route`]: crate::broadcast::peer_registry::PeerRegistry::answered_route
pub(crate) fn answered_route(node: &TransportNode, peer: &str) -> Option<(Vec<u8>, PeerTarget)> {
    let blob = answered(node, peer)?;
    let target = import(node, peer, &blob)?;
    Some((blob, target))
}

/// [`cached`], but never an evicted blob before an answer over it
/// re-admits it; a stale one is dropped.
#[must_use]
pub fn answered(node: &TransportNode, peer: &str) -> Option<Vec<u8>> {
    let peers = node.peers();
    let mut registry = peers.write();
    if let Some(blob) = registry.answered_route(peer) {
        return Some(blob.to_vec());
    }
    registry.drop_stale_route(peer);
    None
}

/// Whether an outbox row must wait before going on `blob`: Veilid evicted
/// its import and no answer over it has re-admitted it (#134 pair run 3b:
/// frames sent on a re-read evicted blob were lost). The row stays queued;
/// one probe per eviction goes beside it, and its answer re-admits the
/// blob and brings the peer's rows forward.
pub(super) fn awaits_answer(
    host: &dyn FriendHost,
    node: &TransportNode,
    peer: &str,
    blob: &[u8],
) -> bool {
    if !node.peers().read().evicted(peer, blob) {
        return false;
    }
    let (_, generation) = cached_at(node, peer);
    // A blob whose probe went unanswered is re-probed by a suspect round,
    // at its pace, not by each attempt of a row.
    if node.liveness().failure_cached(peer, blob) {
        tracing::debug!(peer_tag = %tag(peer), "outbox row waits on the evicted route; it did not answer");
    } else if node.peers().write().claim_eviction_probe(peer) {
        tracing::debug!(peer_tag = %tag(peer), "outbox row waits on the evicted route; probing it");
        super::route_health::probe_beside(host, peer, blob.to_vec(), generation);
    } else {
        tracing::debug!(peer_tag = %tag(peer), "outbox row waits on the evicted route; its probe is out");
    }
    true
}

/// A call over `blob`, decided at route `generation`, was answered: an
/// evicted blob is re-admitted ([`readmit_if_unchanged`]); any other is
/// left as it is.
pub(super) fn answered_over(node: &TransportNode, peer: &str, blob: &[u8], generation: u64) {
    if node.peers().read().evicted(peer, blob) {
        readmit_if_unchanged(node, peer, blob.to_vec(), generation);
    }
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

async fn fetch_profile(
    host: &dyn FriendHost,
    peer: &str,
    retained_profile: Option<&str>,
) -> Option<Vec<u8>> {
    let node = host.node().ok()?;
    let (_, blob, seq) = read_profile_route_using(host, &node, peer, retained_profile).await?;
    if node.liveness().failure_cached(peer, &blob) {
        tracing::debug!(peer_tag = %tag(peer), "profile route is the one we suspect; not using it");
        return None;
    }
    cache(&node, peer, blob.clone());
    super::read_replay::route_read(host, peer, seq);
    tracing::debug!(peer_tag = %tag(peer), "fetched fresh route blob from DHT inline");
    Some(blob)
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
