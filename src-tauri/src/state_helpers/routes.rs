//! Peer route and route-import accessors.

use std::sync::Arc;

use crate::state::AppState;

/// A peer's route blob from the transport's one peer-route cache
/// (`PeerRegistry`, plan E2.1), while it is fresh.
pub fn peer_route(state: &AppState, peer_key: &str) -> Option<Vec<u8>> {
    let node = state.transport.read().clone()?;
    rekindle_transport::operations::dm::route::cached(&node, peer_key)
}

/// The Host's friend operations, for the unported callers of the 1:1 send
/// path (`operations::dm`).
///
/// # Errors
/// The Host has not started.
pub fn friend_host(
    state: &AppState,
) -> Result<Arc<dyn rekindle_transport::operations::friend::FriendHost>, String> {
    state
        .host
        .current()
        .map(|host| host.friend_host())
        .ok_or_else(|| "the host has not started".to_string())
}

/// A peer's name for an OS notice: our nickname for them, else their
/// key's fingerprint (the transport's `friend::label`), never the name
/// their own payload carried. With no Host there is no nickname to hold.
pub fn peer_label(state: &AppState, peer_key: &str) -> String {
    use rekindle_transport::operations::friend;
    friend_host(state).map_or_else(
        |_| friend::short_key(peer_key),
        |host| friend::label(host.as_ref(), peer_key),
    )
}

/// Veilid declared these imported routes dead (`RouteChange`): the
/// transport's decision (`TransportNode::on_dead_remote_routes`, shared
/// with the daemon's dispatch). Returns the peers whose blob was one.
pub fn on_dead_remote_routes(state: &AppState, dead: &[String]) -> Vec<String> {
    state
        .transport
        .read()
        .as_ref()
        .map_or_default(|node| node.on_dead_remote_routes(dead))
}

/// Call a peer over the transport's bounded message port.
pub async fn call_route_blob(
    state: &Arc<AppState>,
    route_blob: &[u8],
    payload: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let node = state.transport.read().clone().ok_or("not attached")?;
    let target = node.import_route(route_blob).map_err(|e| e.to_string())?;
    node.caller()
        .call_direct(&target, payload)
        .await
        .map_err(|e| e.to_string())
}

/// Send a payload over the transport's bounded message port.
pub async fn message_route_blob(
    state: &Arc<AppState>,
    route_blob: &[u8],
    payload: Vec<u8>,
) -> Result<(), String> {
    let node = state.transport.read().clone().ok_or("not attached")?;
    node.send_route_blob(
        route_blob,
        rekindle_types::message::MessageClass::Text,
        payload,
    )
    .await
    .map_err(|e| e.to_string())
}
