//! A peer's route health around each 1:1 fast-path send (plan RH1r-c
//! S1–S6; `crate::liveness::peer`): count the sends that expect an
//! answer, run a suspect round when one is due, and hold the fast path back
//! while the peer is unreachable. The durable chain (the outbox's appends)
//! is never gated here: it is the guaranteed path, the route only the fast
//! one (S6).

use rekindle_codec::capnp_codec::direct::DmTypeId;
use rekindle_route::liveness::Fetched;
use rekindle_types::subscription_events::{FriendEvent, SubscriptionEvent};
use rekindle_utils::log_scrub::tag;

use super::route;
use crate::broadcast::node::TransportNode;
use crate::liveness::probe::Probed;
use crate::operations::friend::FriendHost;

/// Whether a send of `kind` is answered by the peer (a `DmAck`, a reply or
/// a receipt), so its silence counts against their route (S1): not an ack
/// itself, nor an ephemeral frame.
fn expects_answer(kind: DmTypeId) -> bool {
    kind != DmTypeId::DmAck && !kind.is_ephemeral()
}

/// Before a fast-path send to `to`: run a suspect round when one is due
/// (S2, S3). `false` while the peer is unreachable and its backoff step is
/// not up (S4).
pub(crate) async fn before_send(host: &dyn FriendHost, to: &str) -> bool {
    let Ok(node) = host.node() else {
        return true;
    };
    if node.liveness().round_due(to) {
        suspect_round(host, &node, to).await;
    }
    node.liveness().fast_path_allowed(to)
}

/// A send of `kind` to `to` left over the fast path.
pub(crate) fn sent(host: &dyn FriendHost, to: &str, kind: DmTypeId) {
    if let (true, Ok(node)) = (expects_answer(kind), host.node()) {
        node.liveness().sent(to);
    }
}

/// An authenticated frame from `peer` arrived (S5).
pub(crate) fn heard(host: &dyn FriendHost, peer: &str) {
    heard_with_trace(host, peer, false);
}

pub(crate) fn heard_group_control(host: &dyn FriendHost, peer: &str) {
    heard_with_trace(host, peer, true);
}

fn heard_with_trace(host: &dyn FriendHost, peer: &str, group_control: bool) {
    if let Ok(node) = host.node() {
        if node.liveness().heard(peer) {
            if group_control {
                tracing::debug!(
                    operation = "group call control",
                    outcome = "route reachable"
                );
            } else {
                tracing::info!(peer = %peer, reachable = true, "peer route reachability changed");
            }
            publish_reachability(host, peer, true);
        }
    }
}

fn reachability(host: &dyn FriendHost, peer: &str, reachable: bool) {
    tracing::info!(peer = %peer, reachable, "peer route reachability changed");
    publish_reachability(host, peer, reachable);
}

fn publish_reachability(host: &dyn FriendHost, peer: &str, reachable: bool) {
    host.publish(SubscriptionEvent::Friend(FriendEvent::Reachability {
        peer_key: peer.to_string(),
        reachable,
    }));
}

/// One suspect round (S2): re-read the peer's route record; a strictly
/// higher seq replaces the cached route; the record we hold is probed once,
/// beside the send that ran the round (A/B round 5 finding R5-1): the
/// probe's answer never changes which route a hint takes, so the hint does
/// not wait the probe's round trip, or our `app_call` deadline when it is
/// lost, and a lost DmText is hinted again on the outbox's re-ask cadence.
/// The held route stays in use when nothing newer is published, whether
/// the probe answers or not, and with no record to re-read: a probe whose
/// answer was lost on its way back (a one-way loss) cannot be told from a
/// dead route, and with no newer record there is nothing to use instead,
/// so dropping it would only lose the fast path; the owner's republish is
/// the heal (S6). The round still counts toward unreachable (S4), and the
/// held blob stays failure-cached for 120 s, so a refresh after a send
/// error does not take it back.
async fn suspect_round(host: &dyn FriendHost, node: &TransportNode, to: &str) {
    match reread(host, node, to).await {
        Reread::Nothing => {}
        Reread::Installed { seq } => super::read_replay::route_read(host, to, seq),
        Reread::Held {
            blob,
            generation,
            same,
            seq,
        } => {
            // An evicted blob has one probe per eviction, this round's or
            // an outbox send's, whichever claims it first.
            let evicted = node.peers().read().evicted(to, &blob);
            if !evicted || node.peers().write().claim_eviction_probe(to) {
                probe_beside(host, to, blob, generation);
            }
            // A blob read but not held is only probed, not installed: its
            // seq is not yet a route our marker could go into.
            if same {
                // The installed route, read at `seq` (`dm::read_replay`).
                super::read_replay::route_read(host, to, seq);
            }
        }
    }
}

/// What a suspect round's bounded re-read decided (S2): the record re-read
/// once, a newer route installed, and nothing probed or sent.
enum Reread {
    /// No record to re-read, or a stale one.
    Nothing,
    /// The peer republished: the route read at `seq` is installed.
    Installed { seq: u32 },
    /// The read named `blob` at `seq`; `same` when it is the route we hold.
    Held {
        blob: Vec<u8>,
        generation: u64,
        same: bool,
        seq: u32,
    },
}

/// The re-read half of a suspect round: begin the round, read the peer's
/// route record once and install a strictly newer route. Never probes.
async fn reread(host: &dyn FriendHost, node: &TransportNode, to: &str) -> Reread {
    reread_for(host, node, to, false).await
}

/// A ring's bounded re-read of `to`'s route. When the read names the
/// evicted blob we hold, that blob and its generation: the ring is sent on
/// it as its probe, and only the ring call's answer re-admits it
/// ([`route::readmit_if_unchanged`]), so nothing unconfirmed goes on it
/// meanwhile.
pub(super) async fn reread_for_ring(
    host: &dyn FriendHost,
    node: &TransportNode,
    to: &str,
) -> Option<(Vec<u8>, u64)> {
    // A read already named the evicted blob: a retry probes it again,
    // with no second read (#132 ring retries read the route at most once).
    let named = node.peers().read().named_evicted(to);
    if let Some(blob) = named {
        return Some((blob, route::cached_at(node, to).1));
    }
    // An eviction's read is taken even when the budget is spent, and
    // takes the budget when it is free: a ring still reads at most once
    // per budget window unless Veilid evicts the import again.
    let evicted = node.peers().write().claim_eviction_read(to);
    let budget = node.liveness().claim_ring_refetch(to);
    if !(evicted || budget) {
        return None;
    }
    tracing::debug!(
        operation = "ring route",
        reread = if evicted { "eviction" } else { "budget" }
    );
    match reread_for(host, node, to, true).await {
        Reread::Held {
            blob,
            generation,
            same: true,
            ..
        } if node.peers().read().evicted(to, &blob) => Some((blob, generation)),
        _ => None,
    }
}

async fn reread_for(host: &dyn FriendHost, node: &TransportNode, to: &str, ring: bool) -> Reread {
    let live = node.liveness();
    // The generation is read with the held route, before the profile read
    // awaits: a route the watch installs during the read moves it, so a
    // late answer of a probe cannot replace that route.
    let (held, generation) = route::cached_at(node, to);
    if !ring && live.begin_round(to, held.clone()) {
        reachability(host, to, false);
    }
    let Some((_, blob, seq)) = route::read_profile_route(host, to).await else {
        if !ring {
            tracing::debug!(peer_tag = %tag(to), "suspect route: no route record to re-read");
        }
        return Reread::Nothing;
    };
    let fetched = live.observe(to, seq);
    let same = held.as_deref() == Some(blob.as_slice());
    if fetched == Fetched::Stale {
        if !ring {
            tracing::debug!(peer_tag = %tag(to), seq, "suspect route: stale record ignored");
        }
        return Reread::Nothing;
    }
    if (fetched == Fetched::Newer || ring && held.is_none()) && !same {
        if ring {
            route::cache_if_unchanged(node, to, blob, generation);
        } else {
            tracing::info!(peer_tag = %tag(to), seq, "suspect route: the peer republished; using it");
            route::cache(node, to, blob);
        }
        return Reread::Installed { seq };
    }
    if same {
        // The read names the route we hold. One whose import Veilid
        // evicted stays suspect: this read is no proof it delivers, and
        // only an answer over it re-admits it (`PeerRegistry::cache_route`).
        route::cache_if_unchanged(node, to, blob.clone(), generation);
    }
    Reread::Held {
        blob,
        generation,
        same,
        seq,
    }
}

/// A probe of `blob` decided at route `generation` answered: `blob` is
/// cached again and the peer's failure state cleared, only while the
/// peer's cached route is unchanged since; `None` when it moved (a newer
/// blob, a withdrawal, an invalidation), else whether the peer shows
/// reachable again.
pub(in crate::operations::dm) fn settle_answer(
    node: &TransportNode,
    to: &str,
    blob: Vec<u8>,
    generation: u64,
) -> Option<bool> {
    route::readmit_if_unchanged(node, to, blob, generation)
        .then(|| node.liveness().probe_answered(to))
}

/// Run [`probe`] in the unlock scope, off the send's path; `generation`
/// is the peer's route generation as the probe was decided.
pub(super) fn probe_beside(host: &dyn FriendHost, to: &str, blob: Vec<u8>, generation: u64) {
    let owned = host.owned();
    let to = to.to_string();
    host.scope()
        .spawn_or_drop("suspect route probe", async move {
            probe(owned.as_ref(), &to, blob, generation).await;
        });
}

/// Probe the peer's route once with an `app_call` (S2): any answer, a NAK
/// included, shows it delivers and clears its failure cache; with no
/// answer it stays failure-cached, and in use ([`suspect_round`]). An
/// answer arriving after the peer's cached route changed (`generation`
/// moved: a newer blob, a withdrawal, an invalidation) speaks for a route
/// no longer in question: it neither restores `blob` nor clears the
/// peer's failure state (review of cut 1, finding 4).
async fn probe(host: &dyn FriendHost, to: &str, blob: Vec<u8>, generation: u64) {
    let Ok(node) = host.node() else {
        return;
    };
    // The probe is the suspect round's one re-test, at most once per round
    // (S2, S3).
    match node.probe_route(&blob).await {
        Probed::Answered => match settle_answer(&node, to, blob, generation) {
            None => {
                tracing::debug!(peer_tag = %tag(to), "suspect route answered after the route changed: ignored");
            }
            Some(reachable_again) => {
                tracing::info!(peer_tag = %tag(to), "suspect route answered its probe");
                if reachable_again {
                    reachability(host, to, true);
                }
            }
        },
        Probed::ImportFailed(error) => {
            tracing::debug!(peer_tag = %tag(to), error, "suspect route probe: import failed");
            route::invalidate_blob(&node, to, &blob);
        }
        Probed::Silent(error) => {
            tracing::info!(peer_tag = %tag(to), error, "suspect route did not answer its probe");
            // Failure-cached: re-probed by a suspect round, at its pace.
            node.liveness().probe_unanswered(to, blob);
            node.peers().write().release_eviction_probe(to);
        }
    }
}
