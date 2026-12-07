//! STREAM_RESET handler — the sender ends the transfer it names for good:
//! open, it ends as failed for the application; suspended, it is kept no
//! longer (`Inbound::reset`).

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::reset as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;

/// # Errors
///
/// `Codec` for a payload that is no STREAM_RESET.
pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let reset = codec::decode(payload)?;
    tracing::info!(stream_id = header.stream_id, transfer_id = %reset.transfer_id, reason = ?reset.reason_code, "STREAM_RESET received");
    inbound.reset(header.stream_id, reset.transfer_id);
    Ok(())
}
