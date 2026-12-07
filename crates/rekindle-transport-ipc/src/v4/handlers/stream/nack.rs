//! STREAM_NACK handler — the peer refused our outbound transfer: it has
//! ended, its dispatch stops, and the application is told at once
//! (`FrameRouter::on_bulk_refused`), so a sender's waiter resolves with
//! the peer's reason instead of waiting out its timeout.
//!
//! The refusal names its transfer. One naming a transfer that is no
//! longer the one on the stream is of an ended transfer: nothing is
//! stopped, and the application is told the id, which is not its current
//! transfer's.

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::nack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// # Errors
///
/// `Codec` for a payload that is no STREAM_NACK.
pub fn handle(
    in_flight: &crate::v4::bulk::send::Granter,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let nack = codec::decode(payload)?;
    tracing::warn!(
        stream_id = header.stream_id,
        transfer_id = ?nack.transfer_id,
        reason = ?nack.reason_code,
        chunk = nack.rejected_chunk_idx,
        detail = %nack.detail,
        "stream NACK received"
    );
    match nack.transfer_id {
        Some(transfer_id) => in_flight.answered(header.stream_id, transfer_id),
        // A chunk refused where no transfer was open: it is of the
        // transfer this end is dispatching on the stream.
        None => in_flight.stop(header.stream_id),
    }
    router.on_bulk_refused(
        info,
        header.stream_id,
        nack.transfer_id,
        nack.reason_code,
        nack.rejected_chunk_idx,
        nack.detail.as_str(),
    );
    Ok(())
}
