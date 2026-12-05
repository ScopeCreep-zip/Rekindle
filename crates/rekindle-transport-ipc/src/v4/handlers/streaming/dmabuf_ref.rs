//! Handle inbound DmaBufRef — reader side (Tier 3).
//!
//! The buffer's descriptor, and its fence's when it has one, were queued
//! on the sidechannel before this frame was sent. They are taken here,
//! checked to be this buffer's, and handed to the application with the
//! description: the application owns them from then on.
//!
//! Linux-only. The dispatch gates non-Linux with FrameDisallowedInState.

#[cfg(target_os = "linux")]
use std::os::unix::io::OwnedFd;

#[cfg(target_os = "linux")]
use crate::v4::codec::streaming::dmabuf_ref as codec;
#[cfg(target_os = "linux")]
use crate::v4::handlers::HandlerError;
#[cfg(target_os = "linux")]
use crate::v4::router::{ConnectionInfo, FrameRouter};
#[cfg(target_os = "linux")]
use crate::v4::streaming::dmabuf::{role, DmaBufRef};
#[cfg(target_os = "linux")]
use crate::v4::streaming::sidechannel::SideChannel;

/// # Errors
///
/// `Codec` for a malformed description; `FrameDisallowedInState` on a
/// connection without a sidechannel; `DescriptorMissing` when the
/// sidechannel does not hold this buffer's descriptors next.
#[cfg(target_os = "linux")]
pub fn handle(
    sidechannel: Option<&SideChannel>,
    router: &dyn FrameRouter,
    info: &ConnectionInfo,
    payload: &[u8],
) -> Result<(), HandlerError> {
    let dmabuf = codec::decode(payload)?;
    let sidechannel = sidechannel.ok_or(HandlerError::FrameDisallowedInState)?;

    let (buffer_role, buffer) = descriptor(sidechannel, &dmabuf)?;
    let fence = match buffer_role {
        role::BUFFER => None,
        role::BUFFER_FENCED => match descriptor(sidechannel, &dmabuf)? {
            (role::FENCE, fence) => Some(fence),
            _ => return Err(HandlerError::DescriptorMissing { payload_id: dmabuf.payload_id }),
        },
        _ => return Err(HandlerError::DescriptorMissing { payload_id: dmabuf.payload_id }),
    };
    router.on_dmabuf_ref(info, &dmabuf, buffer, fence);
    Ok(())
}

/// The next descriptor on the sidechannel, which must be one of
/// `dmabuf`'s; its role.
#[cfg(target_os = "linux")]
fn descriptor(sidechannel: &SideChannel, dmabuf: &DmaBufRef) -> Result<(u8, OwnedFd), HandlerError> {
    let missing = HandlerError::DescriptorMissing { payload_id: dmabuf.payload_id };
    match sidechannel.recv_tagged_fd() {
        Ok((tag, fd)) if tag.payload_id == u32::from(dmabuf.payload_id) => Ok((tag.flags, fd)),
        Ok((tag, _)) => {
            tracing::warn!(expected = dmabuf.payload_id, received = tag.payload_id, "DmaBufRef: the next descriptor is another buffer's");
            Err(missing)
        }
        Err(error) => {
            tracing::warn!(%error, payload_id = dmabuf.payload_id, "DmaBufRef: descriptor not received");
            Err(missing)
        }
    }
}
