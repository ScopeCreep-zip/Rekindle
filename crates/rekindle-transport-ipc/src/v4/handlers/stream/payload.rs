//! STREAM_PAYLOAD handler — take an inline chunk of an open inbound
//! transfer.

use bytes::Bytes;

use crate::v4::bulk::pool::PlaintextBuf;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;

/// `chunk` is the frame's decrypted buffer, which is the whole chunk: it is
/// handed on as it is.
pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, chunk: &Bytes, session_seq: u64) -> Result<(), HandlerError> {
    inbound.chunk(header.stream_id, header.chunk_index, PlaintextBuf::Owned(chunk.clone()), session_seq)
}
