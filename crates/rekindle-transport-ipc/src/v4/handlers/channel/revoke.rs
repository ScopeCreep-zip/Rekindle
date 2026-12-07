//! CHANNEL_REVOKE handler — the peer withdraws content.
//!
//! The content a reference names is held by the application, not by the
//! transport, so the withdrawal is the application's to act on
//! (`FrameRouter::on_content_revoked`).
//!
//! Nothing else is revoked here: a subscription is ended by
//! CHANNEL_UNSUBSCRIBE (`handlers::channel::unsubscribe`), and a transfer
//! by its sender's STREAM_RESET, on the lane and in the order of the
//! transfer's own frames (`handlers::stream::reset`).

use crate::v4::codec::channel::revoke as codec;
use crate::v4::handlers::HandlerError;
use crate::v4::router::{ConnectionInfo, FrameRouter};

/// # Errors
///
/// `Codec` for a payload that is no REVOKE.
pub fn handle(router: &dyn FrameRouter, info: &ConnectionInfo, payload: &[u8]) -> Result<(), HandlerError> {
    let revoked = codec::decode(payload)?;
    router.on_content_revoked(info, &revoked.content_hash);
    Ok(())
}
