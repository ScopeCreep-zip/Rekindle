//! DATAGRAM_REJECT handler: the peer's application refused a message of
//! ours after taking it.

use crate::v4::codec::datagram::reject as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

pub fn handle(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let reject = codec::decode(payload)?;
    router.on_reject(info, reject.rejected_message_id, reject.reason_code, &reject.detail);
    Ok(())
}
