//! CHANNEL_ACK handler: the peer took messages of ours.

use crate::v4::codec::channel::ack as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

pub fn handle(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let ack = codec::decode(payload)?;
    router.on_ack(info, &ack.message_ids);
    Ok(())
}
