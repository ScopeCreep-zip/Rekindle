//! STREAM_CANCEL handler — the sender stops sending the transfer it
//! names. The receiver keeps the transfer suspended for it to continue,
//! when the session keeps interrupted transfers, and answers with what it
//! holds of it and for how long (`Inbound::cancelled`).

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::cancel as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;

/// # Errors
///
/// `Codec` for a payload that is no STREAM_CANCEL.
pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let cancel = codec::decode(payload)?;
    inbound.cancelled(header.stream_id, cancel.transfer_id, crate::v4::clock::now());
    Ok(())
}
