//! Native geometry controls from the independently reviewed SK0 art, plus
//! a pixel oracle for the logical projection across the installed packs.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_library::SkinFrames;
use tauri::LogicalSize;

use super::{logical::LogicalShape, sizing, skin, ShapeRect, Silhouette};

fn frames(id: &str) -> skin::SkinFrameMap {
    let (_, pack) = rekindle_skin::builtin::find(id).unwrap();
    let canonical = rekindle_skin::validate::run(pack.bytes).unwrap();
    let address = canonical.address();
    skin::decode(SkinFrames {
        id: id.to_owned(),
        tokens_href: rekindle_skin::serve::tokens_href(&address),
        windows: rekindle_skin::serve::frames(&canonical.bytes, &address).unwrap(),
    })
    .unwrap()
}

fn shape(
    frames: &skin::SkinFrameMap,
    frame: SkinWindow,
    canvas: (i32, i32),
    scale: i32,
) -> Silhouette {
    let logical = LogicalSize::new(f64::from(canvas.0), f64::from(canvas.1));
    skin::compute(
        frames,
        Some(frame),
        logical.to_physical(f64::from(scale)),
        f64::from(scale),
    )
    .unwrap()
}

#[test]
fn cosmic_geometry_controls_are_in_surface_coordinates() {
    for (id, canvas, expected) in [
        ("builtin:stealthx", (400, 650), (112, 0, 288, 650)),
        ("builtin:stealthx", (368, 650), (112, 0, 256, 650)),
        ("builtin:combat", (340, 651), (0, 0, 340, 650)),
        ("builtin:combat", (368, 650), (0, 0, 368, 649)),
        ("builtin:symbiosis", (368, 650), (0, 0, 368, 650)),
    ] {
        let source = shape(&frames(id), SkinWindow::Main, canvas, 1);
        let region = LogicalShape::project(&source, canvas, 1).unwrap();
        assert_eq!(region.bounds, expected, "{id} {canvas:?}");
    }
}

/// Raster oracle. Each physical rectangle touches whole logical pixels if
/// any of their physical pixels intersect it. No unrelated frame pixels
/// are filled to make its bounds rectangular.
fn raster(rects: &[ShapeRect], canvas: (i32, i32), scale: i32) -> Vec<bool> {
    let area = usize::try_from(canvas.0 * canvas.1).unwrap();
    let mut result = vec![false; area];
    for rect in rects {
        let right = rect.x + i32::try_from(rect.w).unwrap();
        let bottom = rect.y + i32::try_from(rect.h).unwrap();
        for y in rect.y.div_euclid(scale).max(0)..((bottom + scale - 1) / scale).min(canvas.1) {
            let start = y * canvas.0 + rect.x.div_euclid(scale).max(0);
            let end = y * canvas.0 + ((right + scale - 1) / scale).min(canvas.0);
            result[usize::try_from(start).unwrap()..usize::try_from(end).unwrap()].fill(true);
        }
    }
    result
}

#[test]
fn all_builtin_frames_keep_their_masks_at_minimum_preferred_and_larger_allocations() {
    for pack in rekindle_skin::builtin::PACKS {
        let id = format!("builtin:{}", pack.id);
        let frames = frames(&id);
        for (&frame, (layout, _)) in &frames {
            let min = rekindle_skin::shape::min_window(layout).unwrap();
            let min = LogicalSize::new(i32::from(min.0), i32::from(min.1));
            let (w, h) = sizing::preferred(frame, Some(layout));
            let preferred = LogicalSize::new(w, h).cast::<i32>();
            let larger = LogicalSize::new(preferred.width + 61, preferred.height + 47);
            for size in [min, preferred, larger] {
                let canvas = (size.width, size.height);
                for scale in [1, 2] {
                    let source = shape(&frames, frame, canvas, scale);
                    let logical = LogicalShape::project(&source, canvas, scale).unwrap();
                    let regions: Vec<_> = logical
                        .rects
                        .iter()
                        .map(|&(x, y, w, h)| ShapeRect {
                            x,
                            y,
                            w: u32::try_from(w).unwrap(),
                            h: u32::try_from(h).unwrap(),
                        })
                        .collect();
                    assert!(
                        raster(&regions, canvas, 1) == raster(source.rects(), canvas, scale),
                        "{id} {frame:?} {canvas:?} at {scale}×"
                    );
                }
            }
        }
    }
}

#[test]
fn all_builtin_frames_choose_mode_at_actual_extent_boundaries() {
    use super::WebviewAllocation;
    use rekindle_skin::shape::{MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};
    use tauri::PhysicalSize;

    for pack in rekindle_skin::builtin::PACKS {
        let id = format!("builtin:{}", pack.id);
        let frames = frames(&id);
        for (&frame, (layout, _)) in &frames {
            let (w, h) = rekindle_skin::shape::min_window(layout).unwrap();
            let (w, h) = (u32::from(w), u32::from(h));
            for (width, height, authored) in [
                (w, h, true),
                (w - 1, h, false),
                (w + 1, h, true),
                (w, h - 1, false),
                (w, h + 1, true),
                (w + 1 + w % 2, h + 1 + h % 2, true),
                (w, 1, false),
                (MAX_WINDOW_WIDTH + 1, h, false),
                (w, MAX_WINDOW_HEIGHT + 1, false),
            ] {
                let view = WebviewAllocation {
                    css: (width, height),
                    physical: PhysicalSize::new(width, height),
                    origin: (0, 0),
                    root: (width, height),
                    scale: 1.0,
                    state: 0,
                };
                assert_eq!(
                    skin::authored_region(&frames, frame, view).is_some(),
                    authored,
                    "{id} {frame:?} {width}x{height}"
                );
            }
        }
    }
}

#[test]
fn classic_uses_the_same_skin_in_both_recorded_tiles() {
    use super::WebviewAllocation;
    use tauri::PhysicalSize;

    let frames = frames("builtin:xfire-classic");
    for (frame, (w, h)) in [
        (SkinWindow::Main, (368, 555)),
        (SkinWindow::Chat, (332, 290)),
    ] {
        let view = WebviewAllocation {
            css: (w, h),
            physical: PhysicalSize::new(w, h),
            origin: (0, 0),
            root: (w, h),
            scale: 1.0,
            state: 0,
        };
        assert!(skin::authored_region(&frames, frame, view).is_none());
    }
}

#[test]
fn authored_region_keeps_hit_targets_with_root_offset_and_backing_scale() {
    use super::WebviewAllocation;
    use tauri::PhysicalSize;

    let frames = frames("builtin:symbiosis");
    let frame = SkinWindow::Main;
    let (layout, _) = &frames[&frame];
    let (w, h) = (400, 651);
    let allocation = WebviewAllocation {
        css: (w, h),
        physical: PhysicalSize::new(w * 2, h * 2),
        origin: (7, -3),
        root: (w + 4, h - 5),
        scale: 2.0,
        state: 0,
    };
    let shape = skin::authored_region(&frames, frame, allocation).unwrap();
    let root = (404, 646);
    let region = LogicalShape::project_allocation(&shape, allocation).unwrap();
    let inside = |x, y| {
        region
            .rects
            .iter()
            .any(|&(rx, ry, rw, rh)| x >= rx && x < rx + rw && y >= ry && y < ry + rh)
    };
    let targets = rekindle_skin::shape::input_targets(layout, w, h, 2000);
    assert!(!targets.is_empty());
    let to_i32 = |n| i32::try_from(n).unwrap();
    for t in &targets {
        let x0 = (to_i32(t.x) / 2 + 7).max(0);
        let y0 = (to_i32(t.y) / 2 - 3).max(0);
        let x1 = ((to_i32(t.x + t.width) + 1) / 2 + 7).min(root.0);
        let y1 = ((to_i32(t.y + t.height) + 1) / 2 - 3).min(root.1);
        assert!((y0..y1).all(|y| (x0..x1).all(|x| inside(x, y))), "{t:?}");
    }
    assert!(region
        .rects
        .iter()
        .all(|&(x, y, w, h)| x >= 0 && y >= 0 && x + w <= root.0 && y + h <= root.1));
    assert!(!inside(0, 0));
}
