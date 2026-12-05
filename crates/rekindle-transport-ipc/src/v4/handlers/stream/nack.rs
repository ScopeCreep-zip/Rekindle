//! STREAM_NACK handler — the peer refused our outbound transfer on the
//! stream: its dispatch stops, its retained packets are released (the peer
//! takes no more of it), and the application is told at once
//! (`FrameRouter::on_bulk_refused`), so a sender's waiter resolves with
//! the peer's reason instead of waiting out its timeout.

use std::collections::HashMap;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::nack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

pub fn handle(
    in_flight: &crate::v4::bulk::send::InFlight,
    sent_chunks: &mut HashMap<(u8, u32), u64>,
    retention: &mut RetentionBuffer,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let nack = codec::decode(payload)?;
    tracing::warn!(
        stream_id = header.stream_id,
        reason = ?nack.reason_code,
        chunk = nack.rejected_chunk_idx,
        detail = %nack.detail,
        "stream NACK received"
    );
    in_flight.stop(header.stream_id);
    super::sack::release_stream(sent_chunks, retention, header.stream_id);
    router.on_bulk_refused(info, header.stream_id, nack.reason_code, nack.rejected_chunk_idx, &nack.detail);
    Ok(())
}
