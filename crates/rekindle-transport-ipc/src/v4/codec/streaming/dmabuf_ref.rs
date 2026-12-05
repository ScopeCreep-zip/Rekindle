//! DmaBufRef encode/decode. Fixed 65 bytes on wire.
//!
//! Layout (65): pts (u64) | width (u32) | height (u32) | fourcc (u32) |
//! modifier (u64) | plane_count (u8) | reserved (3) | 4 × (stride u32,
//! offset u32) | payload_id (u8). Planes past `plane_count` are zero.

use crate::v4::codec::{decode_exact, CodecError};
use crate::v4::streaming::dmabuf::{DmaBufPlane, DmaBufRef, Planes, MAX_PLANES};

pub const WIRE_SIZE: usize = DmaBufRef::WIRE_SIZE;

/// Append a DmaBufRef to `buf`: `WIRE_SIZE` bytes.
pub fn encode(dmabuf: &DmaBufRef, buf: &mut Vec<u8>) {
    let planes = dmabuf.planes.as_slice();
    buf.reserve(WIRE_SIZE);
    buf.extend_from_slice(&dmabuf.pts.to_le_bytes());
    buf.extend_from_slice(&dmabuf.width.to_le_bytes());
    buf.extend_from_slice(&dmabuf.height.to_le_bytes());
    buf.extend_from_slice(&dmabuf.fourcc.to_le_bytes());
    buf.extend_from_slice(&dmabuf.modifier.to_le_bytes());
    buf.push(u8::try_from(planes.len()).expect("Planes holds at most MAX_PLANES"));
    buf.extend_from_slice(&[0u8; 3]);
    for at in 0..MAX_PLANES {
        let plane = planes.get(at).copied().unwrap_or_default();
        buf.extend_from_slice(&plane.stride.to_le_bytes());
        buf.extend_from_slice(&plane.offset.to_le_bytes());
    }
    buf.push(dmabuf.payload_id);
}

/// Decode a DmaBufRef from `buf`.
///
/// # Errors
///
/// A `CodecError` for a payload that is not exactly one DmaBufRef, that
/// counts more planes than a format has, or whose planes past its count
/// are not zero.
pub fn decode(buf: &[u8]) -> Result<DmaBufRef, CodecError> {
    decode_exact(buf, |r| {
        let pts = r.u64("pts")?;
        let width = r.u32("width")?;
        let height = r.u32("height")?;
        let fourcc = r.u32("fourcc")?;
        let modifier = r.u64("modifier")?;
        let count = r.u8("plane_count")?;
        r.reserved("dmabuf_pad", 3)?;
        let mut all = [DmaBufPlane::default(); MAX_PLANES];
        for plane in &mut all {
            *plane = DmaBufPlane { stride: r.u32("plane_stride")?, offset: r.u32("plane_offset")? };
        }
        let invalid = |field| CodecError::Invalid { field, value: u64::from(count) };
        let (named, unused) = all.split_at_checked(usize::from(count)).ok_or_else(|| invalid("plane_count"))?;
        if unused.iter().any(|plane| *plane != DmaBufPlane::default()) {
            return Err(invalid("unused_plane"));
        }
        let planes = Planes::new(named).map_err(|_| invalid("plane_count"))?;
        Ok(DmaBufRef { pts, width, height, fourcc, modifier, planes, payload_id: r.u8("payload_id")? })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nv12() -> DmaBufRef {
        let planes = [DmaBufPlane { stride: 3840, offset: 0 }, DmaBufPlane { stride: 3840, offset: 3840 * 2160 }];
        DmaBufRef { pts: 7, width: 3840, height: 2160, fourcc: 0x3231_564E, modifier: 0, planes: Planes::new(&planes).unwrap(), payload_id: 42 }
    }

    fn encoded(dmabuf: &DmaBufRef) -> Vec<u8> {
        let mut buf = Vec::new();
        encode(dmabuf, &mut buf);
        buf
    }

    #[test]
    fn a_dmabuf_ref_round_trips_in_its_fixed_size() {
        let bytes = encoded(&nv12());
        assert_eq!(bytes.len(), WIRE_SIZE);
        assert_eq!(decode(&bytes), Ok(nv12()));
        assert_eq!(decode(&bytes).unwrap().planes.as_slice().len(), 2);
    }

    #[test]
    fn a_plane_count_beyond_a_format_or_a_stray_unused_plane_is_refused() {
        // plane_count is the byte after pts, width, height, fourcc, modifier.
        const PLANE_COUNT: usize = 8 + 4 + 4 + 4 + 8;
        let mut too_many = encoded(&nv12());
        too_many[PLANE_COUNT] = 5;
        assert!(decode(&too_many).is_err());

        let mut stray = encoded(&nv12());
        stray[PLANE_COUNT] = 1;
        assert!(decode(&stray).is_err(), "the second plane is set but not counted");
    }
}
