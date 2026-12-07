//! Handle inbound DmaBufRef — reader side (Tier 3).
//!
//! The buffer's descriptor, with its fence's when it has one, was queued
//! on the sidechannel as one message before this frame was sent. It is
//! taken here, checked to be this buffer's, and handed to the application
//! with the description: the application owns the descriptors from then
//! on.
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::dmabuf_ref as codec;
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::router::{ConnectionInfo, FrameRouter};
#[cfg(target_os = "linux")]
use crate::v4::streaming::sidechannel::{BufferFds, SideChannel};

/// # Errors
///
/// `Codec` for a malformed description; `FrameDisallowedInState` on a
/// connection without a sidechannel; `DescriptorMissing` when the
/// sidechannel does not hold this buffer's descriptors next (whatever it
/// held instead is closed).
#[cfg(target_os = "linux")]
pub fn handle(
    sidechannel: Option<&SideChannel>,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let dmabuf = codec::decode(payload)?;
    let sidechannel = sidechannel.ok_or(HandlerError::FrameDisallowedInState)?;

    let missing = HandlerError::DescriptorMissing { payload_id: dmabuf.payload_id };
    match sidechannel.recv_buffer_fds() {
        Ok((sent_for, BufferFds { buffer, fence })) if sent_for == dmabuf.payload_id => {
            router.on_dmabuf_ref(info, &dmabuf, buffer, fence);
            Ok(())
        }
        Ok((sent_for, _)) => {
            tracing::warn!(expected = dmabuf.payload_id, received = sent_for, "DmaBufRef: the next descriptors are another buffer's");
            Err(missing)
        }
        Err(error) => {
            tracing::warn!(%error, payload_id = dmabuf.payload_id, "DmaBufRef: descriptors not received");
            Err(missing)
        }
    }
}
