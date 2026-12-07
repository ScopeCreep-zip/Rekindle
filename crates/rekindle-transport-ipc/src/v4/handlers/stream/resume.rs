//! STREAM_RESUME and STREAM_RESUME_DENY handlers.
//!
//! A RESUME is the peer continuing a transfer this end keeps suspended
//! (`Inbound::resume`): answered with where to continue (STREAM_HELD) or
//! why not (STREAM_RESUME_DENY), never both and never neither.
//!
//! A RESUME_DENY is the peer's answer to this end's own RESUME: the
//! sender waiting to continue is told why it cannot (`bulk::send`), and
//! sends the transfer anew if it still wants it sent.

use crate::v4::bulk::send::Granter;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::resume as codec;
use crate::v4::codec::stream::resume_deny as deny_codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// # Errors
///
/// `Codec` for a payload that is no STREAM_RESUME; what continuing the
/// transfer gives (`Inbound::resume`).
pub fn handle(
    inbound: &mut Inbound<'_>,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    header: &StreamHeaderInfo,
    payload: &[u8],
    session_seq: u64,
) -> Result<(), HandlerError> {
    let resume = codec::decode(payload)?;
    inbound.resume(router, info, header.stream_id, resume.transfer_id, resume.announced, session_seq, crate::v4::clock::now())
}

/// # Errors
///
/// `Codec` for a payload that is no STREAM_RESUME_DENY.
pub fn denied(in_flight: &Granter, header: &StreamHeaderInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let deny = deny_codec::decode(payload)?;
    tracing::info!(stream_id = header.stream_id, transfer_id = %deny.transfer_id, reason = ?deny.reason_code, "STREAM_RESUME_DENY received");
    if !in_flight.resume_denied(header.stream_id, deny.transfer_id, deny.reason_code) {
        // Its sender gave the resume up before the answer came.
        tracing::debug!(stream_id = header.stream_id, transfer_id = %deny.transfer_id, "STREAM_RESUME_DENY for no resume awaited: dropped");
    }
    Ok(())
}
