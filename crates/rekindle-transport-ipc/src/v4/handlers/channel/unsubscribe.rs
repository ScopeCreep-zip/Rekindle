//! CHANNEL_UNSUBSCRIBE handler.

use crate::v4::codec::channel::unsubscribe as codec;
use crate::v4::handlers::channel::subscribe::SubscriptionRegistry;
use crate::v4::handlers::HandlerError;
use crate::v4::wire::frame_kind::ChannelKind;
use crate::v4::wire::outbound::{OutboundFrame, Payload};

pub fn handle(
    subscriptions: &mut SubscriptionRegistry,
    outbound: &mut Vec<OutboundFrame>,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let unsub = codec::decode(payload)
        ?;

    subscriptions.remove(&unsub.subscription_id);

    let ack = codec::UnsubscribeAckPayload {
        subscription_id: unsub.subscription_id,
    };
    outbound.push(OutboundFrame::Channel {
        kind: ChannelKind::UnsubscribeAck,
        payload: Payload::write(|buf| codec::encode_ack(&ack, buf)),
    });

    Ok(())
}
