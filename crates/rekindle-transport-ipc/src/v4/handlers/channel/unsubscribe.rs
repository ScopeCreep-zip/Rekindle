//! CHANNEL_UNSUBSCRIBE and its answer.

use crate::v4::codec::channel::unsubscribe as codec;
use crate::v4::handlers::channel::subscribe::SubscriptionRegistry;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

/// End the peer's subscription's interest in the topics named, or the
/// subscription when none is named, and answer UNSUBSCRIBE_ACK. Ending
/// what is not registered is answered the same: it is not registered
/// after.
///
/// # Errors
///
/// `Codec` for a payload that is no UNSUBSCRIBE.
pub fn handle(
    subscriptions: &mut SubscriptionRegistry,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let unsub = codec::decode(payload)?;

    if unsub.topic_hashes.is_empty() {
        subscriptions.remove(&unsub.subscription_id);
    } else {
        subscriptions.remove_topics(&unsub.subscription_id, unsub.topic_hashes.iter());
    }

    let ack = codec::UnsubscribeAckPayload { subscription_id: unsub.subscription_id };
    outbound.push(OutboundFrame::Channel {
        kind: ChannelKind::UnsubscribeAck,
        payload: Payload::write(|buf| codec::encode_ack(&ack, buf)),
    });

    Ok(())
}

/// The peer ended what an UNSUBSCRIBE of ours named (UNSUBSCRIBE_ACK): the
/// application is told. No event the peer published before this answer is
/// still to come for it.
///
/// # Errors
///
/// `Codec` for a payload that is no UNSUBSCRIBE_ACK.
pub fn acknowledged(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let ack = codec::decode_ack(payload)?;
    router.on_unsubscribed(info, ack.subscription_id);
    Ok(())
}
