//! DATAGRAM_REPLY handler: the peer's answer to a request of ours.

use bytes::Bytes;

use crate::v4::codec::datagram::reply as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

pub fn handle(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &Bytes) -> Result<(), HandlerError> {
    let reply = codec::decode(payload)?;
    let answer = payload.slice_ref(reply.application_payload);
    router.on_reply(info, reply.message_id, reply.correlation_id, reply.status_phase, answer);
    Ok(())
}
