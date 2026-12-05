//! STREAM_RESET handler — the sender abandons the inbound transfer: it
//! ends as failed for the application. A RESET for a stream with no
//! transfer open is a late frame of an ended transfer, and is dropped.

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::reset as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;

pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let reset = codec::decode(payload)?;
    tracing::info!(stream_id = header.stream_id, reason = ?reset.reason_code, "STREAM_RESET received");
    if inbound.ended_by_sender(header.stream_id, "reset by the sender").is_none() {
        tracing::debug!(stream_id = header.stream_id, "STREAM_RESET for no open transfer: dropped");
    }
    Ok(())
}
