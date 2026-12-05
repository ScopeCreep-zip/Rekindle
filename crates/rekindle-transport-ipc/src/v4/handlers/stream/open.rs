//! STREAM_OPEN handler — open an inbound transfer.

use std::collections::HashMap;
use std::sync::Arc;

use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::codec::stream::open as codec;
use crate::v4::config::SessionConfig;
use crate::v4::handlers::stream::transfer::Inbound;
use crate::v4::handlers::HandlerError;
use crate::v4::stream::flow_control::CreditTracker;
use crate::v4::stream::inbound::Expectation;
use crate::v4::stream::reassembler::Progress;
use crate::v4::wire::clearance::Clearance;

pub fn handle(
    inbound: &mut Inbound<'_>,
    stream_credits: &mut HashMap<u8, CreditTracker>,
    agreed_clearance: Clearance,
    config: &Arc<SessionConfig>,
    header: &StreamHeaderInfo,
    payload: &[u8],
    session_seq: u64,
) -> Result<(), HandlerError> {
    let open = codec::decode(payload)?;

    if open.clearance_required > agreed_clearance {
        return Err(HandlerError::ClearanceInsufficient);
    }

    // A transfer of at most one chunk has no STREAM_FIN (its one chunk
    // carries FIN_FOLLOWS; an empty one has none): its OPEN states what its
    // completion must prove.
    let expected = (open.expected_chunk_count <= 1).then_some(Expectation {
        chunks: open.expected_chunk_count,
        total_bytes: open.expected_total_bytes,
        content_hash: open.content_hash,
    });
    inbound.begin(header.stream_id, open.transfer_id, Progress::start(), expected, session_seq)?;
    stream_credits.insert(
        header.stream_id,
        CreditTracker::new(config.initial_stream_credit_chunks, config.initial_lane_credit_bytes),
    );
    Ok(())
}
