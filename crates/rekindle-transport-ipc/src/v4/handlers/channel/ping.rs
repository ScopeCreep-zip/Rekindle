//! CHANNEL_PING handler — records the peer's progress and answers PONG
//! with ours.

use crate::v4::codec::channel::ping as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// `peer_next_seq` takes the peer's progress over our sequences;
/// `recv_next_seq` is ours over the peer's, echoed in the PONG.
pub fn handle(
    outbound: &mut Vec<OutboundFrame>,
    peer_next_seq: &mut u64,
    recv_next_seq: u64,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let ping = codec::decode(payload)?;

    *peer_next_seq = (*peer_next_seq).max(ping.remote_next_seq);

    let pong = codec::PingPayload {
        ping_nonce: ping.ping_nonce,
        sender_epoch_ns: ping.sender_epoch_ns,
        remote_next_seq: recv_next_seq,
    };

    outbound.push(OutboundFrame::Channel {
        kind: ChannelKind::Pong,
        payload: Payload::write(|buf| codec::encode(&pong, buf)),
    });

    Ok(())
}
