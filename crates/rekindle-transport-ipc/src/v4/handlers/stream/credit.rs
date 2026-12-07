//! STREAM_CREDIT handler — the receiver of our outbound transfer on the
//! stream grants it a higher limit: the sender waiting for credit sends
//! on (`bulk::send`).

use crate::v4::bulk::send::Granter;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::credit as codec;
use crate::v4::handlers::HandlerError;

pub fn handle(in_flight: &Granter, header: &StreamHeaderInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let credit = codec::decode(payload)?;
    in_flight.granted(header.stream_id, credit.transfer_id, credit.chunk_limit);
    Ok(())
}
