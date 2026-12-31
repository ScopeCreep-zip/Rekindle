//! What the node serves of itself: its status, in any state, stopping it,
//! and the factory reset. Each request answers with the type it names
//! (`rekindle_ipc::protocol::Request::Answer`).

use std::sync::Arc;

use rekindle_types::display::{Check, StatusSnapshot};
use rekindle_types::subscription_events::ConversationRef;

use crate::daemon::DaemonState;
use rekindle_ipc::protocol::node::{Attach, Detach, Shutdown, Status, Wipe};
use rekindle_ipc::protocol::{Answer, Handle, IpcResponse, NodeRequest, Refusal};
use rekindle_transport::error::TransportError;
use rekindle_transport::AttachmentState;

use super::DaemonContext;

/// Route one of the node's own requests: the router's one arm for the
/// domain.
pub(crate) async fn route(
    ctx: &DaemonContext,
    state: DaemonState,
    request: NodeRequest,
) -> IpcResponse {
    request.route(&Node { ctx, state }).await
}

/// What answers every request the node serves of itself.
struct Node<'a> {
    ctx: &'a DaemonContext,
    state: DaemonState,
}

/// The complete snapshot: compact status, subscription health and every
/// diagnostic check. A renderer decides how much to show.
impl Handle<Status> for Node<'_> {
    async fn handle(&self, _: Status) -> Answer<Status> {
        let prekeys = prekey_check(self.ctx).await;
        let unread = unread_conversations(self.ctx).await;
        Ok(snapshot(self.ctx, self.state, prekeys, unread))
    }
}

impl Handle<Shutdown> for Node<'_> {
    fn handle(&self, _: Shutdown) -> impl std::future::Future<Output = Answer<Shutdown>> + Send {
        std::future::ready(super::lifecycle::shutdown(self.ctx))
    }
}

/// Factory reset: release the unlock, sweep the whole data root
/// (`host::wipe`), then stop. Protected: the gate reviewed it.
impl Handle<Wipe> for Node<'_> {
    async fn handle(&self, _: Wipe) -> Answer<Wipe> {
        super::identity::wipe_now(self.ctx, self.state).await
    }
}

impl Handle<Attach> for Node<'_> {
    async fn handle(&self, _: Attach) -> Answer<Attach> {
        let transport = self.ctx.require_transport()?;
        transport.attach().await.map_err(|e| network_refused(&e))
    }
}

impl Handle<Detach> for Node<'_> {
    async fn handle(&self, _: Detach) -> Answer<Detach> {
        let transport = self.ctx.require_transport()?;
        transport.detach().await.map_err(|e| network_refused(&e))
    }
}

/// Why the node did not go on or off the network: the desktop's network is
/// the desktop's (409), and the rest is the network's own refusal.
fn network_refused(e: &TransportError) -> Refusal {
    let code = match e {
        TransportError::NetworkNotOwned => 409,
        _ => 500,
    };
    Refusal::new(code, e.to_string())
}

/// How many channels and DMs have an unread message; none while locked.
async fn unread_conversations(ctx: &DaemonContext) -> (usize, usize) {
    let Some(owner) = (ctx.session.read().as_ref()).map(|s| s.identity.public_key_hex.clone())
    else {
        return (0, 0);
    };
    let Ok(db) = ctx.db.current() else {
        return (0, 0);
    };
    let waiting = db
        .call(move |conn| rekindle_db::repo::read_positions::waiting(conn, &owner))
        .await
        .inspect_err(|e| tracing::warn!(error = %e, "unread conversations unreadable"))
        .unwrap_or_default();
    let count = |is_kind: fn(&ConversationRef) -> bool| {
        waiting.iter().filter(|(of, _)| is_kind(of)).count()
    };
    (
        count(|of| matches!(of, ConversationRef::Channel { .. })),
        count(|of| matches!(of, ConversationRef::Dm { .. })),
    )
}

/// `crypto.prekeys` (plan E2.4): the prekey maintenance keeps fresh slots
/// and a head younger than 14 days; anything else means it is failing.
/// `None` while no identity is unlocked.
async fn prekey_check(ctx: &DaemonContext) -> Option<Check> {
    use rekindle_transport::operations::prekeys;
    ctx.db.current().ok()?;
    let host = crate::host::adapters::friends::HostFriends::of(ctx);
    Some(match prekeys::status(&host).await {
        Ok(status) => match rekindle_crypto::signal::prekey_record::prekey_problem(&status) {
            None => Check::pass(
                "crypto.prekeys",
                "crypto",
                format!(
                    "{}/{} fresh slots",
                    status.fresh_slots,
                    rekindle_types::dht_layout::prekeys::SLOT_COUNT
                ),
            ),
            Some(problem) => Check::warn("crypto.prekeys", "crypto", problem)
                .with_description("prekey maintenance is failing"),
        },
        Err(e) => {
            Check::warn("crypto.prekeys", "crypto", "unreadable").with_description(e.to_string())
        }
    })
}

fn snapshot(
    ctx: &DaemonContext,
    state: DaemonState,
    prekeys: Option<Check>,
    (unread_channels, unread_dms): (usize, usize),
) -> StatusSnapshot {
    let session_guard = ctx.session.read();
    let session = session_guard.as_ref();

    let transport_guard = ctx.transport.read();
    let transport = transport_guard.as_ref();
    let snap = transport.map(|t| t.status_snapshot());

    // Subscription system stats
    let sub_guard = ctx.subscriptions.read();
    let (gossip_meshes, gossip_mesh_peers, unread_friend_requests, dedup_entries, dedup_suppressed) =
        if let Some(ref sub_mgr) = *sub_guard {
            let meshes = sub_mgr.meshes().read().len();
            (
                meshes,
                host_mesh_peers(ctx),
                sub_mgr.unread_friend_requests(),
                sub_mgr.dedup_entries(),
                sub_mgr.dedup_suppressed(),
            )
        } else {
            (0, 0, 0, 0, 0)
        };
    drop(sub_guard);

    // Network detail
    let circuit_summary = transport.map_or_default(|t| t.peers().read().circuit_summary());

    // Diagnostic checks
    let mut checks = build_checks(ctx, state, transport, session);
    checks.extend(prekeys);

    StatusSnapshot {
        build: rekindle_ipc::build_identity::current(rekindle_ipc::message::BUILD_ID),
        state: state.as_str().to_string(),
        has_identity: crate::host::identity::list(&ctx.root).is_ok_and(|e| !e.is_empty()),
        identity_public_key: session.map(|s| s.identity.public_key_hex.clone()),
        identity_display_name: session.map(|s| s.identity.display_name.clone()),
        attachment: snap.as_ref().map_or_else(
            || AttachmentState::Detached.to_string(),
            |s| s.attachment.clone(),
        ),
        is_attached: snap.as_ref().is_some_and(|s| s.is_attached),
        public_internet_ready: snap.as_ref().is_some_and(|s| s.public_internet_ready),
        uptime_secs: snap.as_ref().map_or(0, |s| s.uptime_secs),
        peer_count: snap.as_ref().map_or(0, |s| s.peer_count),
        route_allocated: snap.as_ref().is_some_and(|s| s.route_allocated),
        route_age_secs: snap.as_ref().and_then(|s| s.route_age_secs),
        general_route: snap.as_ref().map_or(
            rekindle_types::subscription_events::RouteAvailability::Idle,
            |s| s.general_route,
        ),
        route_paused: snap.as_ref().and_then(|s| s.route_paused),
        own_route_down: snap.as_ref().map_or_default(|s| s.own_route_down.clone()),
        gossip_meshes,
        gossip_mesh_peers,
        unread_channels,
        unread_dms,
        unread_friend_requests,
        dedup_entries,
        dedup_suppressed,
        community_count: session.map_or(0, |s| s.communities.len()),
        friend_count: session.map_or(0, |s| {
            s.friends
                .values()
                .filter(|f| f.friendship_state == rekindle_types::friend::FriendshipState::Accepted)
                .count()
        }),
        circuit_summary,
        checks,
    }
}

/// `transport.attachment`: how well the node is attached.
fn attachment_check(state: AttachmentState) -> Check {
    let (id, category, value) = ("transport.attachment", "transport", state.as_str());
    match state {
        AttachmentState::AttachedStrong
        | AttachmentState::FullyAttached
        | AttachmentState::OverAttached => Check::pass(id, category, value),
        AttachmentState::AttachedWeak
        | AttachmentState::AttachedFair
        | AttachmentState::AttachedGood => Check::warn(id, category, value),
        AttachmentState::Detached | AttachmentState::Attaching | AttachmentState::Detaching => {
            Check::fail(id, category, value)
                .with_description("not attached to Veilid network — check internet connectivity")
        }
    }
}

/// Build all diagnostic checks across all categories.
///
/// Called by [`snapshot`] to populate `StatusSnapshot.checks`.
/// No category filtering — the daemon always produces the full set.
/// Filtering is a client-side rendering concern.
fn build_checks(
    ctx: &DaemonContext,
    state: DaemonState,
    transport: Option<&Arc<rekindle_transport::TransportNode>>,
    session: Option<&rekindle_transport::Session>,
) -> Vec<Check> {
    let mut checks = Vec::new();

    // ── NODE — daemon process health ────────────────────────────────
    checks.push(if state.can_query() {
        Check::pass("node.state", "node", state.as_str())
    } else if state == DaemonState::Locked {
        Check::warn("node.state", "node", state.as_str()).with_description("unlock the daemon")
    } else {
        Check::fail("node.state", "node", state.as_str())
    });

    checks.push(if transport.is_some() {
        Check::pass("node.transport", "node", "started")
    } else {
        Check::fail("node.transport", "node", "not started")
            .with_description("transport failed to start — check Veilid configuration")
    });

    if let Some(t) = transport {
        let snap = t.status_snapshot();
        checks.push(Check::pass(
            "node.uptime",
            "node",
            fmt_uptime(snap.uptime_secs),
        ));
    }

    checks.push(if ctx.audit_chain.lock().is_some() {
        Check::pass("node.audit_chain", "node", "open")
    } else {
        Check::warn("node.audit_chain", "node", "closed")
            .with_description("no identity is unlocked: nothing is recorded")
    });

    // ── TRANSPORT — Veilid network health ───────────────────────────
    if let Some(t) = transport {
        let snap = t.status_snapshot();

        checks.push(attachment_check(t.shared().attachment_state()));

        checks.push(if snap.public_internet_ready {
            Check::pass("transport.public_internet", "transport", "true")
        } else {
            Check::warn("transport.public_internet", "transport", "false")
                .with_description("NAT traversal may be incomplete")
        });

        checks.push(if snap.route_allocated {
            Check::pass(
                "transport.route",
                "transport",
                format!("allocated (age: {}s)", snap.route_age_secs.unwrap_or(0)),
            )
        } else {
            Check::warn("transport.route", "transport", "not allocated")
                .with_description("no private route — peers cannot reach this node")
        });

        checks.push(if snap.peer_count > 0 {
            Check::pass(
                "transport.peer_count",
                "transport",
                snap.peer_count.to_string(),
            )
        } else {
            Check::warn("transport.peer_count", "transport", "0")
                .with_description("no known peers — node may be isolated")
        });
    } else {
        checks.push(
            Check::fail("transport.status", "transport", "not started")
                .with_description("transport node failed to start"),
        );
    }

    // ── CRYPTO — cryptographic material health ──────────────────────
    checks.push(if ctx.signing_key.read().is_some() {
        Check::pass("crypto.signing_key", "crypto", "loaded")
    } else {
        Check::warn("crypto.signing_key", "crypto", "not loaded")
            .with_description("signing key not in memory — daemon is locked")
    });

    let mek_entries = ctx.mek_cache.read().total_entries();
    let mek_channels = ctx.mek_cache.read().channel_count();
    checks.push(Check::pass(
        "crypto.mek_cache",
        "crypto",
        format!("{mek_entries} entries across {mek_channels} channels"),
    ));

    // ── STORAGE — persistence health ────────────────────────────────
    checks.push(match crate::host::identity::list(&ctx.root) {
        Ok(entries) if !entries.is_empty() => Check::pass(
            "storage.identities",
            "storage",
            format!("{} on this device", entries.len()),
        ),
        Ok(_) => Check::warn("storage.identities", "storage", "none")
            .with_description("no identity yet — create one with `rekindle init`"),
        Err(e) => Check::fail("storage.identities", "storage", e.to_string())
            .with_description("the identity registry cannot be read"),
    });

    checks.push(if ctx.db.current().is_ok() {
        Check::pass("storage.identity_db", "storage", "open")
    } else {
        Check::warn("storage.identity_db", "storage", "closed")
            .with_description("no identity is unlocked")
    });

    let config_path = ctx.config_dir.display().to_string();
    checks.push(if ctx.config_dir.exists() {
        Check::pass("storage.config_dir", "storage", &config_path)
    } else {
        Check::warn("storage.config_dir", "storage", &config_path)
            .with_description("config directory missing")
    });

    // ── NETWORK — peer and circuit health ───────────────────────────
    if let Some(t) = transport {
        let peer_reg = t.peers();
        let peers = peer_reg.read();
        let summary = peers.circuit_summary();

        checks.push(if summary.total > 0 {
            Check::pass("network.peers_total", "network", summary.total.to_string())
        } else {
            Check::warn("network.peers_total", "network", "0")
        });
        checks.push(Check::pass(
            "network.peers_healthy",
            "network",
            summary.healthy.to_string(),
        ));

        if summary.degraded > 0 {
            checks.push(
                Check::warn(
                    "network.peers_degraded",
                    "network",
                    summary.degraded.to_string(),
                )
                .with_description("some peers have degraded connections"),
            );
        }
        if summary.circuit_open > 0 {
            checks.push(
                Check::fail(
                    "network.peers_circuit_open",
                    "network",
                    summary.circuit_open.to_string(),
                )
                .with_description("circuit breakers tripped — peers unreachable"),
            );
        }
    } else {
        checks.push(Check::fail(
            "network.status",
            "network",
            "transport not started",
        ));
    }

    // ── IDENTITY — identity health (no secrets exposed) ─────────────
    if let Some(session) = session {
        checks.push(Check::pass("identity.initialized", "identity", "yes"));

        let pk = &session.identity.public_key_hex;
        let pk_short = rekindle_utils::text::abbreviate(pk, 8, 4);
        checks.push(Check::pass("identity.public_key", "identity", pk_short));
        checks.push(Check::pass(
            "identity.display_name",
            "identity",
            &session.identity.display_name,
        ));
        checks.push(Check::pass(
            "identity.communities",
            "identity",
            session.communities.len().to_string(),
        ));

        let has_profile = !session.identity.profile_dht_key.is_empty();
        let has_mailbox = !session.identity.mailbox_dht_key.is_empty();
        let has_friends = !session.identity.friend_list_dht_key.is_empty();
        // Only the own-records stage names a key, once its record is held
        // (live finding 24): an unnamed one is not yet held.
        let held = |has: bool| if has { "ok" } else { "not yet held" };
        let dht_value = format!(
            "profile:{} mailbox:{} friends:{}",
            held(has_profile),
            held(has_mailbox),
            held(has_friends),
        );
        checks.push(if has_profile && has_mailbox && has_friends {
            Check::pass("identity.dht_records", "identity", dht_value)
        } else {
            Check::warn("identity.dht_records", "identity", dht_value)
        });
    } else {
        checks.push(
            Check::fail("identity.initialized", "identity", "no")
                .with_description("initialize an identity"),
        );
    }

    // ── SUBSCRIPTIONS — event system health ─────────────────────────
    let sub_guard = ctx.subscriptions.read();
    if let Some(ref sub_mgr) = *sub_guard {
        let meshes = sub_mgr.meshes().read().len();
        checks.push(Check::pass(
            "subscriptions.gossip_meshes",
            "subscriptions",
            format!("{meshes} meshes, {} peers", host_mesh_peers(ctx)),
        ));
        checks.push(Check::pass(
            "subscriptions.poll_loop",
            "subscriptions",
            "active",
        ));
    } else {
        checks.push(
            Check::warn("subscriptions.status", "subscriptions", "not initialized")
                .with_description("subscription manager created during unlock"),
        );
    }

    checks
}

/// Format seconds as human-readable uptime.
/// The fan-out targets across our communities: the Host's mesh (plan E3.4
/// S5), the roster's live members by their `M`/6 routes.
fn host_mesh_peers(ctx: &DaemonContext) -> usize {
    let Some(ctx) = ctx.this.upgrade() else {
        return 0;
    };
    let communities: Vec<String> = ctx.communities.map().read().keys().cloned().collect();
    let governance = crate::host::adapters::governance::HostGovernance::new(ctx);
    communities
        .iter()
        .map(|c| governance.mesh_peers(c).len())
        .sum()
}

fn fmt_uptime(secs: u64) -> String {
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m {}s", secs % 60);
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{hours}h {}m", mins % 60);
    }
    let days = hours / 24;
    format!("{days}d {}h", hours % 24)
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
