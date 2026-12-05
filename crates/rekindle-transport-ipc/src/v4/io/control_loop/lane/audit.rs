//! Audit lane task — Audit (0x04) frames.

use super::state::AuditState;
use super::FrameLoop;
use crate::v4::io::control_loop::{LaneInbox, ReadSignal};

pub async fn run(
    mut rx: LaneInbox,
    mut state: AuditState,
    mut frame_loop: FrameLoop,
) {
    tracing::debug!("audit lane: task started");

    while let Some(signal) = rx.recv().await {
        match signal {
            ReadSignal::Frame(frame) => {
                tracing::debug!(session_seq = frame.envelope.session_seq, "audit lane: frame received");
                let handled = frame_loop
                    .handle_frame(frame, |parts, outbound| {
                        crate::v4::dispatch::inbound::dispatch_audit(&mut state, outbound, parts)
                    })
                    .await;
                if let Err(exit) = handled {
                    tracing::debug!(?exit, "audit lane: exiting");
                    break;
                }
            }
            ReadSignal::Finished(outcome) => {
                tracing::info!(?outcome, "audit lane: read task finished — shutting down");
                break;
            }
        }
    }
    tracing::debug!("audit lane: task exiting");
}
