//! Native geometry controls from the independently reviewed SK0 art, plus
//! a pixel oracle for the logical projection across the installed packs.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_library::SkinFrames;
use tauri::LogicalSize;

use super::{logical::LogicalShape, sizing, skin, ShapeRect, Silhouette};

fn builtin_source(id: &str) -> (&'static [u8], &'static str) {
    use rekindle_skin::{builtin, conform};

    let (index, pack) = builtin::find(conform::pack_id(id)).unwrap();
    let address = if id == conform::ID {
        conform::address()
    } else {
        builtin::address(index)
    };
    (pack.bytes, address)
}

fn frames(id: &str) -> skin::SkinFrameMap {
    let (bytes, address) = builtin_source(id);
    skin::decode(SkinFrames {
        id: id.to_owned(),
        tokens_href: rekindle_skin::serve::tokens_href(address),
        windows: rekindle_skin::serve::frames(bytes, address).unwrap(),
    })
    .unwrap()
}

fn builtin_ids() -> impl Iterator<Item = String> {
    rekindle_skin::builtin::PACKS
        .iter()
        .map(|pack| format!("builtin:{}", pack.id))
        .chain(std::iter::once(rekindle_skin::conform::ID.to_owned()))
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
    for id in builtin_ids() {
        let frames = frames(&id);
        for (&frame, (layout, _)) in &frames {
            let min = rekindle_skin::shape::min_window(layout).unwrap();
            let min = LogicalSize::new(i32::from(min.0), i32::from(min.1));
            let (w, h) = sizing::preferred(frame, Some(layout)).unwrap();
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
    use rekindle_skin::shape::{MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};

    for id in builtin_ids() {
        let frames = frames(&id);
        for (&frame, (layout, _)) in &frames {
            let (w, h) = rekindle_skin::shape::authored_minimum(frame, layout).unwrap();
            let (w, h) = (u32::from(w), u32::from(h));
            // Above the served maximum the skin lays reflowed, as below its
            // minimum (ADR 0024): a size past the minimum is authored only
            // within it (StealthX's buddy list is 400 wide at least and at
            // most, so 401 is reflowed).
            let (max_w, max_h) = rekindle_skin::shape::max_window(frame, layout).unwrap();
            let within = |width: u32, height: u32| {
                max_w.is_none_or(|m| width <= u32::from(m))
                    && max_h.is_none_or(|m| height <= u32::from(m))
            };
            let mut cases = vec![
                (w, h, true),
                (w - 1, h, false),
                (w + 1, h, within(w + 1, h)),
                (w, h - 1, false),
                (w, h + 1, within(w, h + 1)),
                (
                    w + 1 + w % 2,
                    h + 1 + h % 2,
                    within(w + 1 + w % 2, h + 1 + h % 2),
                ),
                (w, 1, false),
                (MAX_WINDOW_WIDTH + 1, h, false),
                (w, MAX_WINDOW_HEIGHT + 1, false),
            ];
            if let Some(m) = max_w {
                cases.extend([(u32::from(m), h, true), (u32::from(m) + 1, h, false)]);
            }
            if let Some(m) = max_h {
                cases.extend([(w, u32::from(m), true), (w, u32::from(m) + 1, false)]);
            }
            for (width, height, authored) in cases {
                assert_eq!(
                    skin::authored_region(&frames, frame, tile(width, height)).is_some(),
                    authored,
                    "{id} {frame:?} {width}x{height}"
                );
            }
        }
    }
}

fn tile(width: u32, height: u32) -> super::WebviewAllocation {
    super::WebviewAllocation {
        css: (width, height),
        physical: tauri::PhysicalSize::new(width, height),
        origin: (0, 0),
        root: (width, height),
        scale: 1.0,
        state: 0,
    }
}

#[test]
fn community_reflows_at_332_by_290_even_when_the_pack_design_fits() {
    for pack in ["symbiosis", "symbiosis-access", "onyx", "alloy", "simple-x"] {
        let id = format!("builtin:{pack}");
        let frames = frames(&id);
        let frame = SkinWindow::Community;
        let (layout, _) = &frames[&frame];
        let (w, h) = rekindle_skin::shape::min_window(layout).unwrap();
        assert!(
            w <= 332 && h <= 290,
            "{id} must pass the old design-only check"
        );
        assert!(
            skin::authored_region(&frames, frame, tile(332, 290)).is_none(),
            "{id}"
        );
    }
}

fn assert_served_boundary(
    frames: &skin::SkinFrameMap,
    frame: SkinWindow,
    served: (u16, u16),
    case: &str,
) {
    let (width, height) = (u32::from(served.0), u32::from(served.1));
    let allocation = tile(width, height);
    let region = skin::authored_region(frames, frame, allocation)
        .unwrap_or_else(|| panic!("{case} reflows at its served minimum {width}x{height}"));
    assert!(
        LogicalShape::project_allocation(&region, allocation).is_some(),
        "{case} cannot project its authored input into the GTK root"
    );
    for (w, h) in [(width - 1, height), (width, height - 1)] {
        assert!(
            skin::authored_region(frames, frame, tile(w, h)).is_none(),
            "{case} is still authored below its served minimum at {w}x{h}"
        );
    }
}

#[test]
fn builtins_fit_app_content_at_their_served_minima_and_choose_modes_in_both_tiles() {
    use rekindle_skin::shape::{content_area, content_minimum, min_window};
    use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

    for id in builtin_ids() {
        let frames = frames(&id);
        let (bytes, address) = builtin_source(&id);
        let sheet = rekindle_skin::serve::stylesheet(bytes, address).unwrap();
        for label in [
            "buddy-list",
            "chat-0123456789abcdef",
            "chat-g0123456789abcdef0123456789abcdef",
            "community-0123456789abcdef",
            "profile-0123456789ab",
        ] {
            let frame = skin::frame_of_label(label);
            if label.starts_with("profile-") {
                assert_eq!(frame, None, "Profile uses app chrome for {id}");
                continue;
            }
            let frame = frame.unwrap();
            let Some((layout, _)) = frames.get(&frame) else {
                assert_eq!(
                    (id.as_str(), frame),
                    ("builtin:total-chaos", SkinWindow::Chat)
                );
                assert!(sheet.shells.iter().all(|shell| shell.window != frame));
                for (w, h) in [(368, 555), (332, 290), (480, 550)] {
                    assert!(skin::authored_region(&frames, frame, tile(w, h)).is_none());
                }
                assert_eq!(sizing::preferred(frame, None), Some((480.0, 550.0)));
                continue;
            };
            let shell = sheet
                .shells
                .iter()
                .find(|s| s.window == frame && s.popup.is_none())
                .unwrap();
            let served = (shell.min_width, shell.min_height);
            assert_served_boundary(&frames, frame, served, &format!("{id} {label}"));
            let (preferred_w, preferred_h) = sizing::preferred(frame, Some(layout)).unwrap();
            assert!(preferred_w >= f64::from(served.0) && preferred_h >= f64::from(served.1));
            let design = min_window(layout).unwrap();
            let (need_w, need_h) = content_minimum(frame);
            assert!(served.0 >= need_w && served.1 >= need_h);
            let role = match frame {
                SkinWindow::Main => NodeRole::Views,
                SkinWindow::Chat | SkinWindow::Community => NodeRole::Slot(SlotKey::ChatArea),
            };
            for (w, h) in [(368, 555), (332, 290)] {
                let (_, _, content_w, content_h) = content_area(layout, u32::from(w), u32::from(h));
                let slots_fit = layout
                    .tree
                    .as_ref()
                    .unwrap()
                    .boxes(i32::from(w), i32::from(h))
                    .into_iter()
                    .filter(|(node, _)| node.role == role)
                    .all(|(_, [x, y, width, height])| {
                        let right = (x + width).min(i32::from(w));
                        let bottom = (y + height).min(i32::from(h));
                        right - x.max(0) >= i32::from(need_w)
                            && bottom - y.max(0) >= i32::from(need_h)
                    });
                let fits = w >= design.0
                    && h >= design.1
                    && content_w >= i64::from(need_w)
                    && content_h >= i64::from(need_h)
                    && slots_fit;
                let authored =
                    skin::authored_region(&frames, frame, tile(u32::from(w), u32::from(h)))
                        .is_some();
                assert_eq!(authored, fits, "{id} {label} at {w}x{h}");
            }
        }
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

/// Cosmicedge (skc46t): the window geometry announced to the compositor is the skin's body, so
/// its outline wraps the body and a side tab sits outside it. Over every frame of every
/// built-in, at a size each mode lays, behind a nonzero webview origin at scales 1 and 2, the
/// margins equal the root less the body: the layout's outsets around the canvas laid
/// authored, the bare canvas laid reflowed.
#[test]
fn announced_margins_are_the_skin_body_and_never_the_roots_slack() {
    use super::presentation::{LayoutMode, Presentation};
    use super::WebviewAllocation;
    use tauri::PhysicalSize;

    // Settled (the webview over the whole root), the margins are the body's room in the
    // canvas: the outsets authored, none reflowed. With slack round the webview (GTK mid-
    // resize), nothing is announced: the slack fed back into the window manager's sizing on
    // X11 (skc47t: a 220 px request laid 207 px), so the margins never read it.
    let mut modes = [0usize; 2];
    for id in builtin_ids() {
        let frames = frames(&id);
        for (&frame, (layout, _)) in &frames {
            let Some((min_w, min_h)) = rekindle_skin::shape::min_window(layout) else {
                continue;
            };
            let sizes = [
                (u32::from(min_w) + 40, u32::from(min_h) + 60),
                (u32::from(min_w) / 2, u32::from(min_h) / 2),
            ];
            for (css, scale) in sizes.into_iter().flat_map(|c| [(c, 1u32), (c, 2)]) {
                for (origin, root) in [((0, 0), css), ((5, 7), (css.0 + 9, css.1 + 11))] {
                    let allocation = WebviewAllocation {
                        css,
                        physical: PhysicalSize::new(css.0 * scale, css.1 * scale),
                        origin,
                        root,
                        scale: f64::from(scale),
                        state: 0,
                    };
                    let mut state = Presentation::default();
                    state.select(1);
                    state.allocation(Some(allocation));
                    assert!(state.reconcile(1, "k", |a| skin::authored_region(&frames, frame, a)));
                    state.frame(|a, mode| skin::body(&frames, frame, a.css, mode));
                    let authored = skin::authored_region(&frames, frame, allocation).is_some();
                    let mode = if authored {
                        LayoutMode::Authored
                    } else {
                        LayoutMode::Reflowed
                    };
                    let out = &layout.outsets;
                    let want = if root != css {
                        None
                    } else if authored {
                        modes[1] += 1;
                        Some([out.left, out.right, out.top, out.bottom].map(i32::from))
                    } else {
                        modes[0] += 1;
                        Some([0; 4])
                    };
                    assert_eq!(
                        state.margins(),
                        want,
                        "{id} {frame:?} {css:?} x{scale} {mode:?} root {root:?}"
                    );
                }
            }
        }
    }
    assert!(modes[0] > 0 && modes[1] > 0, "both modes laid: {modes:?}");
}
