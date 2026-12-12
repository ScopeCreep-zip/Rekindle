//! The daemon's outbound gossip — PATH 2 of the three-path model.
//!
//! One entry point replacing three partial ones. `presence_adapter`,
//! `governance_adapter` and `mek_rotation` each implemented
//! `send_to_mesh` by hand-translating the `CommunityEnvelope` variants
//! they happened to need into transport's postcard `GossipPayload`
//! helpers, each ending in an error for anything else ("only Control
//! envelopes are gossiped", "only MEKRotated is wired on the daemon
//! track"). Three translations of one operation, each with a different
//! hole in it.
//!
//! They now all send here, and this encodes the envelope the way the
//! desktop does — Cap'n Proto `CommunityEnvelope` inside a
//! `SignedEnvelope`, after the `'G'` ingress tag on `app_message`
//! (`rekindle_codec::ingress::gossip_datagram`, plan E2.3). That is what makes
//! cross-track gossip work at all: before this the daemon put postcard
//! bytes inside a `TypeId::GossipBroadcast` frame, which no desktop peer
//! could parse, and rejected the desktop's unframed Cap'n Proto in
//! return. Every variant now crosses, including `WatchRelay` (§14.3) and
//! the whole `Control(..)` family.
//!
//! ## Why a worker channel
//!
//! `rekindle_gossip::send_to_mesh_raw` spawns its per-peer fan-out, so
//! the `Arc<D>` it holds must be `'static`. The daemon's single
//! `Arc<DaemonContext>` deliberately stops at `dispatch` — 68 handler
//! functions take `&DaemonContext` — and the three `Deps::send_to_mesh`
//! methods are sync, so none of them can await or produce an `Arc`. Same
//! constraint the MEK rotation hit, same resolution: senders push onto a
//! channel, and one worker spawned at startup owns the `Arc`.
//!
//! Reusing one adapter across every broadcast is also what makes
//! `GossipDeps::resolve_gate` do its job — the single-flight gate only
//! coalesces if the racing callers share it.

use std::sync::Arc;

use rekindle_codec::community::envelope::{CommunityEnvelope, SignedEnvelope};
use rekindle_gossip::StillWanted;

use super::dispatch::DaemonContext;
use super::gossip_adapter::DaemonGossipAdapter;

/// One broadcast for the worker.
pub enum GossipRequest {
    /// Something we are originating — sign it and fan it out.
    ///
    /// Boxed because `CommunityEnvelope` is far larger than a
    /// `SignedEnvelope` (it inlines every control variant, the largest
    /// being a bootstrap bundle), and an unboxed enum would pay that
    /// size on every forward too.
    Originate {
        community_id: String,
        envelope: Box<CommunityEnvelope>,
        /// Handed off only while this holds (`rekindle_gossip::StillWanted`).
        still: Option<StillWanted>,
    },
    /// Something a peer signed that we are relaying one hop further.
    ///
    /// Kept distinct from `Originate` because a forward must **not** be
    /// re-signed: the envelope carries its author's signature, and
    /// replacing it would make every relayed message look like ours and
    /// destroy attribution. Only the TTL differs from what we received.
    Forward(SignedEnvelope),
    /// A broadcast of ours held for want of peers, sent now that the mesh
    /// has one, with the predicate it was first sent under.
    Held(SignedEnvelope, Option<StillWanted>),
}

impl std::fmt::Debug for GossipRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Originate {
                community_id,
                still,
                ..
            } => f
                .debug_struct("Originate")
                .field("community_id", community_id)
                .field("conditional", &still.is_some())
                .finish_non_exhaustive(),
            Self::Forward(signed) => f.debug_tuple("Forward").field(signed).finish(),
            Self::Held(signed, still) => f
                .debug_tuple("Held")
                .field(signed)
                .field(&still.is_some())
                .finish(),
        }
    }
}

/// Handle used by adapters to broadcast.
pub type GossipSender = tokio::sync::mpsc::UnboundedSender<GossipRequest>;

/// Receiving half, owned by the worker.
pub type GossipReceiver = tokio::sync::mpsc::UnboundedReceiver<GossipRequest>;

/// Create the sender/worker channel pair.
#[must_use]
pub fn channel() -> (GossipSender, GossipReceiver) {
    tokio::sync::mpsc::unbounded_channel()
}

/// Queue an envelope for broadcast. Never blocks; never fails loudly.
///
/// Gossip is PATH 2 — "Durability: None" in the architecture — so a
/// dropped broadcast is a latency event, not a correctness one. The
/// SMPL write on PATH 1 already carries the content and PATH 3 picks it
/// up. Callers therefore get `()` rather than a `Result` they would only
/// log.
pub fn send(tx: &GossipSender, community_id: &str, envelope: &CommunityEnvelope) {
    send_while(tx, community_id, envelope, None);
}

/// [`send`], each hand-off made only while `still` holds
/// (`rekindle_gossip::StillWanted`).
pub fn send_while(
    tx: &GossipSender,
    community_id: &str,
    envelope: &CommunityEnvelope,
    still: Option<StillWanted>,
) {
    if tx
        .send(GossipRequest::Originate {
            community_id: community_id.to_string(),
            envelope: Box::new(envelope.clone()),
            still,
        })
        .is_err()
    {
        tracing::debug!(
            community = %community_id,
            "gossip: worker gone, dropping broadcast"
        );
    }
}

/// Relay a peer's envelope one hop further, unmodified but for the TTL
/// the transport already decremented.
pub fn forward(tx: &GossipSender, envelope: SignedEnvelope) {
    let _ = tx.send(GossipRequest::Forward(envelope));
}

/// Send a broadcast of ours held for want of peers, each hand-off only
/// while `still` holds.
pub fn send_held(tx: &GossipSender, envelope: SignedEnvelope, still: Option<StillWanted>) {
    let _ = tx.send(GossipRequest::Held(envelope, still));
}

/// Drain broadcast requests until the host's exit is done: the worker
/// stops after the exit's teardown, not at the stop request, so the
/// teardown's own sends (the quit's `HeadAdvanced` hint, plan E3.4) go out
/// on a signal stop as on a lock.
///
/// One adapter for the worker's lifetime — see the module docs on
/// `resolve_gate`. Each request is awaited to the point where the
/// crate spawns its own fan-out, so a slow peer cannot stall the queue.
pub async fn run_worker(ctx: Arc<DaemonContext>, mut rx: GossipReceiver) {
    let adapter = Arc::new(DaemonGossipAdapter::new(Arc::clone(&ctx)));
    tracing::info!("gossip worker started");
    while let Some(Some(request)) = ctx.shutdown.run_until_workers_stop(rx.recv()).await {
        if let Some(community) = removed_from(&ctx, &request) {
            // Every sender checks the removal itself; this one is the
            // backstop for a send queued before the teardown.
            tracing::info!(community, "gossip: nothing sent for a removed community");
            continue;
        }
        let send = async {
            match request {
                GossipRequest::Originate {
                    community_id,
                    envelope,
                    still,
                } => {
                    if let Err(error) = rekindle_gossip::send_to_mesh_while(
                        Arc::clone(&adapter),
                        &community_id,
                        &envelope,
                        still,
                    ) {
                        tracing::warn!(
                            community = %community_id,
                            %error,
                            "gossip: broadcast pipeline error"
                        );
                    }
                }
                GossipRequest::Forward(signed) | GossipRequest::Held(signed, None) => {
                    let community_id = signed.community_id.clone();
                    if let Err(error) = rekindle_gossip::send_to_mesh_raw(
                        Arc::clone(&adapter),
                        &community_id,
                        signed,
                    ) {
                        tracing::warn!(community = %community_id, %error, "queued gossip datagram refused");
                    }
                }
                GossipRequest::Held(signed, still @ Some(_)) => {
                    let community_id = signed.community_id.clone();
                    // No id and no error text: an error may name the community.
                    if rekindle_gossip::send_to_mesh_raw_while(
                        Arc::clone(&adapter),
                        &community_id,
                        signed,
                        still,
                    )
                    .is_err()
                    {
                        tracing::warn!("held gossip broadcast refused");
                    }
                }
            }
        };
        // Gossip is PATH 2 with "Durability: None": a send cut off at
        // the workers' stop costs latency, never content.
        if ctx.shutdown.run_until_workers_stop(send).await.is_none() {
            break;
        }
    }
    tracing::info!("gossip worker stopped");
}

/// The community `request` is for, when we were removed from it (plan
/// E3.2 S9 own removal): a removed member sends nothing for it, neither
/// its own gossip nor a relay of anyone's, as Signal's inactive group.
fn removed_from<'r>(ctx: &DaemonContext, request: &'r GossipRequest) -> Option<&'r str> {
    let community = match request {
        GossipRequest::Originate { community_id, .. } => community_id,
        GossipRequest::Forward(signed) | GossipRequest::Held(signed, _) => &signed.community_id,
    };
    ctx.communities
        .own_removal(community)
        .is_some()
        .then_some(community.as_str())
}
