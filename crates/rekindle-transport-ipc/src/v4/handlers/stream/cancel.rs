//! STREAM_CANCEL handler — the sender cancels the inbound transfer: it ends
//! as failed for the application. With RESUME negotiated, the receiver's
//! own progress (chunks and bytes delivered, the content hash aggregator
//! over them) is kept for a later STREAM_RESUME; the acknowledgement
//! reports that progress to the sender, which resumes from it.

use std::sync::Arc;

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::cancel as codec;
use crate::v4::config::SessionConfig;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::resume::{ResumeRegistry, ResumeState};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

pub fn handle(
    inbound: &mut Inbound<'_>,
    resume_registry: &mut ResumeRegistry,
    active_capabilities: CapabilityBits,
    config: &Arc<SessionConfig>,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let cancel = codec::decode(payload)?;
    let Some(closed) = inbound.ended_by_sender(header.stream_id, "cancelled by the sender") else {
        // Nothing open on the stream: acknowledge that nothing is held.
        inbound.outbound.push(cancel_ack(header.stream_id, cancel.transfer_id, 0, 0));
        return Ok(());
    };
    if closed.transfer_id != cancel.transfer_id {
        tracing::warn!(
            stream_id = header.stream_id, open = %closed.transfer_id, cancelled = %cancel.transfer_id,
            "STREAM_CANCEL names another transfer than the one open; the open one is cancelled",
        );
    }

    let chunks_through = u32::try_from(closed.progress.next_chunk).unwrap_or(u32::MAX);
    let bytes_through = closed.progress.bytes;
    if active_capabilities.contains(CapabilityBits::RESUME) {
        resume_registry.register(ResumeState::new(
            closed.transfer_id,
            closed.progress,
            inbound.inbound_link,
            crate::v4::clock::now(),
            config.resume_config.eligibility_window,
        ));
    }
    inbound.outbound.push(cancel_ack(header.stream_id, closed.transfer_id, bytes_through, chunks_through));
    Ok(())
}

/// STREAM_CANCEL_ACK reporting what the receiver holds of `transfer_id`.
fn cancel_ack(stream_id: u8, transfer_id: uuid::Uuid, bytes_through: u64, chunks_through: u32) -> OutboundFrame {
    let held = codec::StreamCancelPayload { transfer_id, bytes_through, chunks_through };
    OutboundFrame::Data {
        stream_id,
        kind: StreamKind::CancelAck,
        chunk_index: 0,
        payload: Payload::write(|buf| codec::encode(&held, buf)),
    }
}
