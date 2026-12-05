//! STREAM_FIN handler — the sender's statement of what the transfer's
//! completion must prove; the transfer settles once every chunk is in.

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::fin as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::inbound::Expectation;

pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, payload: &[u8], session_seq: u64) -> Result<(), HandlerError> {
    let fin = codec::decode(payload)?;
    // The FIN's chunk index is the transfer's chunk count.
    inbound.expect(
        header.stream_id,
        Expectation { chunks: header.chunk_index, total_bytes: fin.total_bytes, content_hash: fin.final_content_hash },
        session_seq,
    )
}
