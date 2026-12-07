//! STREAM_HELD handler — the peer states what it holds of a transfer of
//! ours. It answers a RESUME this end is waiting on, whose sender then
//! continues from there (`bulk::send`); or it answers a CANCEL, and the
//! application is told what the peer keeps and for how long
//! (`FrameRouter::on_bulk_held`), which is what it decides on whether to
//! continue the transfer later or send it anew.

use crate::v4::bulk::send::Granter;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::held as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// # Errors
///
/// `Codec` for a payload that is no STREAM_HELD.
pub fn handle(
    in_flight: &Granter,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let stated = codec::decode(payload)?;
    tracing::debug!(stream_id = header.stream_id, transfer_id = %stated.transfer_id, held = ?stated.held, "STREAM_HELD received");
    if !in_flight.held(header.stream_id, stated.transfer_id, stated.held) {
        router.on_bulk_held(info, header.stream_id, stated.transfer_id, stated.held);
    }
    Ok(())
}
