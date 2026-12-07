//! A DMA-BUF's description: its planes are bounded by the type, so a
//! description that exists names only planes a format has.

use rekindle_transport_ipc::v4::streaming::dmabuf::{DmaBufPlane, Planes, TooManyPlanes, MAX_PLANES};

fn plane(stride: u32, offset: u32) -> DmaBufPlane {
    DmaBufPlane { stride, offset }
}

#[test]
fn planes_hold_exactly_the_planes_given() {
    // NV12 at 4K: Y at 0, UV after the Y plane.
    let nv12 = [plane(3840, 0), plane(3840, 3840 * 2160)];
    assert_eq!(Planes::new(&nv12).unwrap().as_slice(), nv12);
    // Packed BGRA: one plane.
    let bgra = [plane(3840 * 4, 0)];
    assert_eq!(Planes::new(&bgra).unwrap().as_slice(), bgra);
    assert_eq!(Planes::new(&[]).unwrap().as_slice(), [] as [DmaBufPlane; 0]);
    assert_eq!(Planes::default().as_slice(), [] as [DmaBufPlane; 0]);
}

#[test]
fn every_plane_count_a_format_has_is_held_and_one_more_is_refused() {
    let most = [plane(1, 0); MAX_PLANES];
    assert_eq!(Planes::new(&most).unwrap().as_slice().len(), MAX_PLANES);
    let beyond = [plane(1, 0); MAX_PLANES + 1];
    assert_eq!(Planes::new(&beyond), Err(TooManyPlanes(MAX_PLANES + 1)));
}
