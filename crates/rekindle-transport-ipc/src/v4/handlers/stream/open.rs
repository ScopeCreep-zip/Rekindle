//! STREAM_OPEN handler — open an inbound transfer, held from its first
//! chunk to its end to what the OPEN announces of it
//! (`stream::inbound::Announced`).

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::open as codec;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::reassembler::Progress;
use crate::v4::wire::clearance::Clearance;

/// # Errors
///
/// `Codec` for a payload that is no STREAM_OPEN; `ClearanceInsufficient`
/// for a transfer above the session's clearance; what opening it gives
/// (`Inbound::begin`).
pub fn handle(
    inbound: &mut Inbound<'_>,
    agreed_clearance: Clearance,
    header: &StreamHeaderInfo,
    payload: &[u8],
    session_seq: u64,
) -> Result<(), HandlerError> {
    let open = codec::decode(payload)?;

    if open.clearance_required > agreed_clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    inbound.begin(header.stream_id, open.transfer_id, Progress::start(), open.announced, session_seq)
}
