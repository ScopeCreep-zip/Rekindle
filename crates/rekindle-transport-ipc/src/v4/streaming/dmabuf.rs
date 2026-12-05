//! DMA-BUF pass-through for GPU-to-GPU frame transfer (Tier 3).
//!
//! A buffer crosses as two things: its descriptor (and an optional fence's)
//! on the sidechannel, queued first, and a [`DmaBufRef`] on the connection
//! describing it. The receiver takes the descriptors when the DmaBufRef
//! arrives and hands both to the application; each sidechannel message
//! states its [`role`] and the payload id of the DmaBufRef it belongs to.
//!
//! GPU import and export are the application's: this crate carries the
//! buffer and its description.

/// The most planes a pixel format has here.
pub const MAX_PLANES: usize = 4;

/// What a descriptor on the sidechannel is (`FdTag::flags`).
pub mod role {
    /// A DMA-BUF with no fence.
    pub const BUFFER: u8 = 0x01;
    /// A DMA-BUF whose fence follows in the next message.
    pub const BUFFER_FENCED: u8 = 0x02;
    /// The fence of the DMA-BUF before it.
    pub const FENCE: u8 = 0x03;
}

/// Per-plane layout descriptor for multi-planar pixel formats.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaBufPlane {
    pub stride: u32,
    pub offset: u32,
}

/// More planes than [`MAX_PLANES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooManyPlanes(pub usize);

impl std::fmt::Display for TooManyPlanes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} planes, more than the {MAX_PLANES} a format has", self.0)
    }
}

impl std::error::Error for TooManyPlanes {}

/// A buffer's planes: at most [`MAX_PLANES`] (1 for packed, 2 for NV12, 3
/// for YUV420P).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Planes {
    count: u8,
    planes: [DmaBufPlane; MAX_PLANES],
}

impl Planes {
    /// # Errors
    ///
    /// `TooManyPlanes` for more than [`MAX_PLANES`].
    pub fn new(planes: &[DmaBufPlane]) -> Result<Self, TooManyPlanes> {
        let count = u8::try_from(planes.len()).ok().filter(|count| usize::from(*count) <= MAX_PLANES).ok_or(TooManyPlanes(planes.len()))?;
        let mut held = [DmaBufPlane::default(); MAX_PLANES];
        held[..planes.len()].copy_from_slice(planes);
        Ok(Self { count, planes: held })
    }

    #[must_use]
    pub fn as_slice(&self) -> &[DmaBufPlane] {
        &self.planes[..usize::from(self.count)]
    }
}

/// A DMA-BUF's description, sent on the connection after its descriptor
/// was queued on the sidechannel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DmaBufRef {
    /// Presentation timestamp (nanoseconds, monotonic clock).
    pub pts: u64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// DRM fourcc format code (e.g., DRM_FORMAT_NV12 = 0x3231564E).
    pub fourcc: u32,
    /// DRM format modifier (e.g., I915_FORMAT_MOD_Y_TILED).
    pub modifier: u64,
    pub planes: Planes,
    /// Names this buffer among those in flight: its descriptors on the
    /// sidechannel carry the same id (`FdTag::payload_id`).
    pub payload_id: u8,
}

impl DmaBufRef {
    pub const WIRE_SIZE: usize = 65;
}
