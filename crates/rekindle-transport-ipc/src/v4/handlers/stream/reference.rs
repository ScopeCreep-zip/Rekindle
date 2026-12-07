//! STREAM_REFERENCE handler — the peer offers a transfer by naming its
//! content. The application says whether it holds content of that address
//! and size (`FrameRouter::on_bulk_reference`): if it does, the transfer
//! is complete for it with nothing sent, and the peer is told as it is of
//! any completed transfer (STREAM_ACK); if not, the peer is refused
//! (STREAM_NACK, with the application's code) and sends the content in
//! full.

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::ack as ack_codec;
use crate::v4::codec::stream::reference as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::frame_kind::StreamKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// # Errors
///
/// Why the reference is refused: undecodable, above the session's
/// clearance, named on a stream that carries a transfer, or of content
/// the application does not hold.
pub fn handle(
    inbound: &mut Inbound<'_>,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let reference = codec::decode(payload)?;

    // A sender may only offer at or below the clearance its session agreed.
    if reference.sender_clearance > info.clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }
    // A stream carries one transfer at a time, however it is made.
    if inbound.transfers.is_open(header.stream_id) {
        return Err(HandlerError::StreamAlreadyOpen(header.stream_id));
    }

    router.on_bulk_reference(info, header.stream_id, reference.transfer_id, &reference.content_hash, reference.total_bytes)?;

    let ack = ack_codec::StreamAckPayload {
        transfer_id: reference.transfer_id,
        ack_byte_count: reference.total_bytes,
        // No chunk was sent.
        ack_chunk_count: 0,
        audit: inbound.chain,
    };
    inbound.outbound.push(OutboundFrame::Data {
        stream_id: header.stream_id,
        kind: StreamKind::Ack,
        chunk_index: 0,
        payload: Payload::write(|buf| ack_codec::encode(&ack, buf)),
    });
    Ok(())
}
