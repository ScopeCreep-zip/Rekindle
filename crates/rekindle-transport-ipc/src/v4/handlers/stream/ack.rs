//! STREAM_ACK handler — the peer holds the whole of our outbound transfer:
//! release every packet that carried its chunks, and report it complete.

use std::collections::HashMap;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::ack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

pub fn handle(
    sent_chunks: &mut HashMap<(u8, u32), u64>,
    retention: &mut RetentionBuffer,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let ack = codec::decode(payload)?;
    tracing::info!(
        stream_id = header.stream_id,
        transfer_id = %ack.transfer_id,
        ack_byte_count = ack.ack_byte_count,
        ack_chunk_count = ack.ack_chunk_count,
        "ACK handler: received STREAM_ACK"
    );

    super::sack::release_stream(sent_chunks, retention, header.stream_id);
    router.on_bulk_acknowledged(info, header.stream_id, ack.transfer_id, ack.ack_byte_count, ack.ack_chunk_count);
    Ok(())
}
