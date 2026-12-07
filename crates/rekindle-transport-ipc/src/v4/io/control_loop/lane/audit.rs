//! Audit lane task — Audit (0x04) frames.

use super::state::AuditState;
use super::FrameLoop;
use crate::v4::io::control_loop::LaneInbox;

pub async fn run(
    mut rx: LaneInbox,
    mut state: AuditState,
    mut frame_loop: FrameLoop,
) -> super::LaneEnd {
    tracing::debug!("audit lane: task started");

    while let Some(frame) = rx.recv().await {
        tracing::debug!(session_seq = frame.envelope.session_seq, "audit lane: frame received");
        let handled = frame_loop
            .handle_frame(frame, None, |parts, _| crate::v4::dispatch::inbound::dispatch_audit(&mut state, parts))
            .await;
        if let Err(exit) = handled {
            tracing::debug!(?exit, "audit lane: exiting");
            return Some(exit.outcome());
        }
    }
    tracing::debug!("audit lane: the read task ended — task exiting");
    None
}
