//! Admin dispatch handlers: Agent*, Policy, Network*.
//!
//! Subscribe/Unsubscribe are handled server-side in the IPC bus router
//! via EventRouter — they never reach daemon dispatch.

use crate::daemon::DaemonState;
use rekindle_ipc::message::AgentType;
use rekindle_ipc::protocol::IpcResponse;
use rekindle_ipc::server::DAEMON_AGENT_NAME;

use super::{state_error, DaemonContext};

// ── Network ─────────────────────────────────────────────────────────────

/// Handle NetworkStatus — detailed transport node status.
pub(crate) fn handle_network_status(ctx: &DaemonContext, state: DaemonState) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let transport_guard = ctx.transport.read();
    let Some(ref transport) = *transport_guard else {
        return IpcResponse::error(503, "transport not started");
    };

    let snap = transport.status_snapshot();
    let peer_reg = transport.peers();
    let peers = peer_reg.read();
    let circuit = peers.circuit_summary();

    IpcResponse::ok(&serde_json::json!({
        "attachment": snap.attachment,
        "is_attached": snap.is_attached,
        "public_internet_ready": snap.public_internet_ready,
        "uptime_secs": snap.uptime_secs,
        "peer_count": snap.peer_count,
        "route_allocated": snap.route_allocated,
        "route_age_secs": snap.route_age_secs,
        // The indicator's smoothed bars (plan E7.2), as `NetworkEvent::Strength`
        // last published them, so the CLI and a late-starting TUI show them.
        "bars": ctx.network_strength.shown(),
        "circuit_summary": {
            "total": circuit.total,
            "healthy": circuit.healthy,
            "degraded": circuit.degraded,
            "circuit_open": circuit.circuit_open,
        },
    }))
}

/// Handle NetworkPeers — peer snapshot for display.
pub(crate) fn handle_network_peers(ctx: &DaemonContext, state: DaemonState) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let transport_guard = ctx.transport.read();
    let Some(ref transport) = *transport_guard else {
        return IpcResponse::error(503, "transport not started");
    };

    let peers = transport.peers();
    let snapshot = peers.read().snapshot();
    IpcResponse::ok(&snapshot)
}

// ── Agent Management ────────────────────────────────────────────────────

/// Install the separate key approved by an administrator through the Host review.
pub(crate) async fn handle_agent_register(
    ctx: &DaemonContext,
    public_key: &str,
    name: &str,
    agent_type: AgentType,
    capabilities: &[String],
) -> IpcResponse {
    if let Err(error) =
        crate::daemon::clients::register_agent(ctx, public_key, name, agent_type, capabilities)
            .await
    {
        return IpcResponse::error(error.code, error.message);
    }

    IpcResponse::ok(&serde_json::json!({
        "registered": true,
        "name": name,
        "agent_type": format!("{agent_type:?}"),
        "capabilities": capabilities,
    }))
}

/// Handle AgentRevoke — remove an agent from the ClearanceRegistry. The
/// daemon's own registration is not revocable: it is how the bus routes
/// every request.
pub(crate) async fn handle_agent_revoke(ctx: &DaemonContext, name: &str) -> IpcResponse {
    if name == DAEMON_AGENT_NAME {
        return IpcResponse::error(409, "the daemon's own registration cannot be revoked");
    }
    match crate::daemon::clients::revoke(ctx, name).await {
        Ok(generation) => IpcResponse::ok(&serde_json::json!({
            "revoked": true,
            "name": name,
            "generation": generation,
        })),
        Err(error) => IpcResponse::error(error.code, error.message),
    }
}

// ── Policy ──────────────────────────────────────────────────────────────

/// Handle PolicyReload — reload authorization policy from disk through the
/// host's one loader (`host::policy::load_layered`): the system layer, then
/// the user layer, each only tightening. A layer that does not parse fails
/// the reload and leaves the active policy unchanged.
pub(crate) fn handle_policy_reload(ctx: &DaemonContext) -> IpcResponse {
    let policy = match crate::host::policy::load_layered(&ctx.config_dir) {
        Ok(policy) => policy,
        Err(e) => return IpcResponse::error(500, e.to_string()),
    };

    *ctx.policy.write() = policy.clone();

    IpcResponse::ok(&serde_json::json!({
        "reloaded": true,
        "max_gossip_ttl": policy.max_gossip_ttl,
    }))
}
