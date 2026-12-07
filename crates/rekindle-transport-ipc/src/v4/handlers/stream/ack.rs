//! STREAM_ACK handler — the peer holds the whole of our outbound transfer:
//! what it states of its inbound audit chain is compared with our outbound
//! one, the transfer has ended, and it is reported complete.

use tokio::sync::mpsc;

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::ack as codec;
use crate::v4::handlers::audit::checkpoint::compare;
use crate::v4::handlers::HandlerError;
use crate::v4::io::control_loop::audit_merge::{ChainInput, Direction};
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// # Errors
///
/// `Codec` for a payload that is no STREAM_ACK.
pub fn handle(
    in_flight: &crate::v4::bulk::send::Granter,
    chains: &mpsc::Sender<ChainInput>,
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

    // What the peer chained of ours is what this end chained of its own.
    compare(chains, Direction::Outbound, ack.audit);
    in_flight.answered(header.stream_id, ack.transfer_id);
    router.on_bulk_acknowledged(info, header.stream_id, ack.transfer_id, ack.ack_byte_count, ack.ack_chunk_count);
    Ok(())
}
