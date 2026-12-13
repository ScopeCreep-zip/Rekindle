//! The voice session's community-envelope sends, reached by `deps_impl`:
//! the spawned mesh send the joins use, and the two awaited sends a leave
//! uses at a session's end (plan C7.27, defect 100), each answering how
//! many peers it was handed off to.

use rekindle_codec::community::envelope::CommunityEnvelope;

use crate::state::AppState;

/// Spawned on the session's scope: the joins' mesh fan-out, each hand-off
/// made only while `still` holds when given (a join of ours, never handed
/// off once our leave of its channel began).
pub(super) fn to_mesh(
    state: &AppState,
    community_id: &str,
    envelope: &CommunityEnvelope,
    still: Option<rekindle_gossip::StillWanted>,
) {
    match crate::state_helpers::host_governance(state) {
        Ok(host) => match still {
            Some(still) => host.send_to_mesh_while(community_id, envelope, still),
            None => host.send_to_mesh_impl(community_id, envelope),
        },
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
    handed_off(
        crate::services::community::send_to_channel_peers_now(
            state,
            community_id,
            channel_id,
            envelope,
        )
        .await,
        "voice adapter: direct channel send failed",
    )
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
    handed_off(
        host.send_to_mesh_awaited(community_id, envelope).await,
        "voice adapter: awaited mesh send failed",
    )
}

/// How many peers an awaited send was handed off to; `0` when it failed,
/// logged as `failure` alone: the error's text can name the community or
/// the channel, which never reach a log.
fn handed_off(sent: Result<usize, String>, failure: &'static str) -> usize {
    sent.unwrap_or_else(|_| {
        tracing::debug!("{failure}");
        0
    })
}

#[cfg(test)]
#[path = "envelope_sends_tests.rs"]
mod tests;
