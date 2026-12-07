//! CHANNEL_CREDIT handler — the peer grants our outbound transfers a
//! higher session limit and states the window each starts with.
//!
//! Handled by the Data lane (`FrameType::processing_lane`), which holds
//! the session's outbound transfers.

use crate::v4::bulk::send::Granter;
use crate::v4::codec::channel::credit as codec;
use crate::v4::handlers::HandlerError;

pub fn handle(in_flight: &Granter, payload: &[u8]) -> Result<(), HandlerError> {
    let credit = codec::decode(payload)?;
    in_flight.granted_session(credit.session_chunk_limit, credit.stream_window_chunks);
    Ok(())
}
