//! STREAM_PAYLOAD and STREAM_FAULT handler — take an inline chunk of an
//! open inbound transfer. A FAULT chunk carries the sender's fault record
//! in place of payload; both are chunks of the transfer's content.

use bytes::Bytes;

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::io::lane_channels::PlaintextBuf;

/// `chunk` is the frame's decrypted buffer, which is the whole chunk: it is
/// handed on as it is.
pub fn handle(inbound: &mut Inbound<'_>, header: &StreamHeaderInfo, chunk: &Bytes, session_seq: u64) -> Result<(), HandlerError> {
    inbound.chunk(header.stream_id, header.chunk_index, PlaintextBuf::Owned(chunk.clone()), session_seq)
}
