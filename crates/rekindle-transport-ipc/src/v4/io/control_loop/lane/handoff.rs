//! Handoff lane task — Streaming (0x05) frames.

use std::sync::Arc;

use crate::v4::router::{ConnectionInfo, FrameRouter};

use super::state::HandoffState;
use super::FrameLoop;
use crate::v4::io::control_loop::LaneInbox;

pub async fn run(
    mut rx: LaneInbox,
    mut state: HandoffState,
    mut frame_loop: FrameLoop,
    router: Arc<dyn FrameRouter>,
    info: ConnectionInfo,
) -> super::LaneEnd {
    let mut end = None;
    tracing::debug!(conn_id = state.conn_id, "handoff lane: task started");
    #[cfg(target_os = "linux")]
    tracing::debug!(
        offered = state.offered.len(),
        has_sidechannel = state.sidechannel.is_some(),
        has_pending_fds = state.pending_arena_fds.is_some(),
        "handoff lane: arena state"
    );

    while let Some(frame) = rx.recv().await {
        tracing::debug!(
            session_seq = frame.envelope.session_seq,
            plaintext_len = frame.plaintext.len(),
            "handoff lane: frame received"
        );
        let handled = frame_loop
            .handle_frame(frame, None, |parts, outbound| {
                crate::v4::dispatch::inbound::dispatch_handoff(&mut state, router.as_ref(), &info, outbound, parts)
            })
            .await;
        if let Err(exit) = handled {
            tracing::debug!(?exit, "handoff lane: exiting");
            end = Some(exit.outcome());
            break;
        }
    }

    // The peer reads no more: the slots it held of our arenas are ours
    // again, and a writer waiting for one is woken to find the session
    // over.
    #[cfg(target_os = "linux")]
    for offered in &state.offered {
        offered.reclaim_all_inflight();
    }
    tracing::debug!("handoff lane: task exiting");
    end
}
