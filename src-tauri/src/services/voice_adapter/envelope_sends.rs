//! The voice session's community-envelope sends, reached by `deps_impl`:
//! the spawned mesh send the joins use, and the two awaited sends a leave
//! uses at a session's end (plan C7.27, defect 100), each answering how
//! many peers it was handed off to.

use rekindle_codec::community::envelope::CommunityEnvelope;

use crate::state::AppState;

/// Spawned on the session's scope: the joins' mesh fan-out.
pub(super) fn to_mesh(state: &AppState, community_id: &str, envelope: &CommunityEnvelope) {
    match crate::state_helpers::host_governance(state) {
        Ok(host) => host.send_to_mesh_impl(community_id, envelope),
        Err(e) => tracing::debug!(error = %e, "voice adapter: no host for the mesh send"),
    }
}

/// Awaited until handed to Veilid: the leave's copy to the channel's
/// roster.
pub(super) async fn to_channel_now(
    state: &std::sync::Arc<AppState>,
    community_id: &str,
    channel_id: &str,
    envelope: &CommunityEnvelope,
) -> usize {
    crate::services::community::send_to_channel_peers_now(state, community_id, channel_id, envelope)
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(error = %e, "voice adapter: direct channel send failed");
            0
        })
}

/// Awaited until handed to Veilid: the leave's copy to the community mesh.
pub(super) async fn to_mesh_now(
    state: &AppState,
    community_id: &str,
    envelope: &CommunityEnvelope,
) -> usize {
    let host = match crate::state_helpers::host_governance(state) {
        Ok(host) => host,
        Err(e) => {
            tracing::debug!(error = %e, "voice adapter: no host for the awaited mesh send");
            return 0;
        }
    };
    host.send_to_mesh_awaited(community_id, envelope)
        .await
        .unwrap_or_else(|e| {
            tracing::debug!(error = %e, "voice adapter: awaited mesh send failed");
            0
        })
}
