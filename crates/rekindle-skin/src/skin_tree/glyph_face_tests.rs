//! Item 12c over every built-in: the Communities glyph's cover and glyph
//! take the copied art's colours in each state, the glyph is no symbol of
//! its strip, and a knob clone's face is its own.

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::{RegionState, SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{GlyphFace, NodeGlyph, NodeRole, SkinNode, ViewKey};

use super::super::cover::{icon_box, state_frame};
use super::super::test_support::pack;
use super::{largest_run, mask, Icon, STATES};
use crate::builtin;
use crate::manifest;

const C: ViewKey = ViewKey::Communities;

fn main_of(id: &str) -> WindowLayout {
    let mut m = manifest::served(&pack(id)).unwrap();
    m.windows.remove(&SkinWindow::Main).unwrap()
}

/// Every Communities clone under `nodes` whose label has a cover (a glyph's
/// or a copied word's), with its siblings.
fn covered<'a>(nodes: &'a [SkinNode], out: &mut Vec<(&'a SkinNode, &'a [SkinNode])>) {
    for n in nodes {
        let clone = matches!(n.role, NodeRole::Tab(C) | NodeRole::Knob(C));
        if clone && n.label.as_ref().is_some_and(|l| l.cover.is_some()) {
            out.push((n, nodes));
        }
        covered(&n.children, out);
    }
}

/// Every Communities glyph node under `nodes`, with its siblings.
fn glyphs<'a>(nodes: &'a [SkinNode], out: &mut Vec<(&'a SkinNode, &'a [SkinNode])>) {
    for n in nodes {
        if n.label.as_ref().and_then(|l| l.glyph) == Some(NodeGlyph::Communities) {
            out.push((n, nodes));
        }
        glyphs(&n.children, out);
    }
}

/// Each tree root of `layout`: its main tree, then its popups'.
fn roots(layout: &WindowLayout) -> Vec<&[SkinNode]> {
    layout
        .tree
        .iter()
        .map(|t| t.root.as_slice())
        .chain(layout.popups.values().map(|p| p.tree.root.as_slice()))
        .collect()
}

fn face(faces: &rekindle_types::dto::skin_tree::GlyphFaces, s: RegionState) -> &GlyphFace {
    match s {
        RegionState::Hover => &faces.hover,
        RegionState::Down => &faces.down,
        RegionState::Disabled => &faces.disabled,
        RegionState::Selected => &faces.selected,
        _ => &faces.normal,
    }
}

fn hex(p: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
}

/// The glyph clones of every built-in: `(pack, node, siblings)`.
fn every_clone(
    layouts: &[(&'static str, WindowLayout)],
) -> Vec<(&'static str, SkinNode, Vec<SkinNode>)> {
    let mut out = Vec::new();
    for (id, layout) in layouts {
        for root in roots(layout) {
            let mut found = Vec::new();
            glyphs(root, &mut found);
            out.extend(found.into_iter().map(|(n, s)| (*id, n.clone(), s.to_vec())));
        }
    }
    out
}

/// The covered clones of every built-in: `(pack, node)`.
fn every_covered(layouts: &[(&'static str, WindowLayout)]) -> Vec<(&'static str, SkinNode)> {
    let mut out = Vec::new();
    for (id, layout) in layouts {
        for root in roots(layout) {
            let mut found = Vec::new();
            covered(root, &mut found);
            out.extend(found.into_iter().map(|(n, _)| (*id, n.clone())));
        }
    }
    out
}

fn layouts() -> Vec<(&'static str, WindowLayout)> {
    builtin::PACKS
        .iter()
        .map(|b| (b.id, main_of(b.id)))
        .collect()
}

/// Every Communities glyph a built-in serves (Symbiosis's icon tab,
/// Combat's knob stop) carries a face for each state its node draws,
/// one ground per cover row. Before item 12c the label had no faces (the
/// shell filled the cover with `bg.secondary` and drew the glyph in
/// `accent.text`), and Combat's knob stop had no label at all.
#[test]
fn every_glyph_clone_serves_a_face_for_every_state() {
    let all = layouts();
    let clones = every_clone(&all);
    let ids: Vec<(&str, &str)> = clones.iter().map(|(p, n, _)| (*p, n.id.as_str())).collect();
    assert_eq!(
        ids,
        [
            ("symbiosis", "ButtonVideosTab.Communities"),
            ("combat", "Knob03.Communities"),
        ]
    );
    let is_hex = |s: &str| {
        s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
    };
    for (id, n, _) in &clones {
        let label = n.label.as_ref().unwrap();
        let cover = label
            .cover
            .unwrap_or_else(|| panic!("{id} {}: no cover", n.id));
        let faces = label
            .faces
            .as_ref()
            .unwrap_or_else(|| panic!("{id} {}: no faces", n.id));
        for s in STATES {
            let f = face(faces, s);
            assert_eq!(f.ground.len(), usize::from(cover[3]), "{id} {s:?}");
            assert!(f.ground.iter().all(|g| is_hex(g)), "{id} {s:?} {f:?}");
            assert!(is_hex(&f.ink) && is_hex(&f.shade), "{id} {s:?} {f:?}");
            assert_ne!(
                f.ink,
                f.ground[f.ground.len() / 2],
                "{id} {s:?}: ink on its own ground"
            );
        }
    }
}

/// Each state's ground rows, ink and shade are pixels of the copied art
/// as drawn in that state, decoded here on their own: a ground row a
/// colour of that row of the frame, the ink and shade colours inside the
/// cover. Symbiosis's are the Videos plate's flank (the brandmesh
/// report's own reading: `#504C47` to `#3E3D3C` Normal, `#C65500` to
/// `#964400` hover, `#F18B00` to `#D67100` down) under its white
/// clapperboard; before item 12c every state was the flat `#141414`.
#[test]
fn glyph_faces_are_the_donor_state_pixels() {
    let all = layouts();
    for (id, n) in every_covered(&all) {
        let package = pack(id);
        let label = n.label.as_ref().unwrap();
        let [cx, cy, cw, ch] = label.cover.unwrap().map(usize::from);
        let faces = label.faces.as_ref().unwrap();
        for s in STATES {
            let (frame, dx, dy) = state_frame(&n, &package, s).unwrap().unwrap();
            let (l, t) = (
                usize::try_from(i32::try_from(cx).unwrap() - dx).unwrap(),
                usize::try_from(i32::try_from(cy).unwrap() - dy).unwrap(),
            );
            let px = |x: usize, y: usize| {
                hex(frame
                    .get_pixel(u32::try_from(x).unwrap(), u32::try_from(y).unwrap())
                    .0)
            };
            let f = face(faces, s);
            for (r, g) in f.ground.iter().enumerate() {
                let row: Vec<String> = (0..frame.width() as usize).map(|x| px(x, t + r)).collect();
                assert!(
                    row.contains(g),
                    "{id} {s:?} row {r}: {g} not in the art's row"
                );
            }
            let inside: Vec<String> = (t..t + ch)
                .flat_map(|y| (l..l + cw).map(move |x| (x, y)))
                .map(|(x, y)| px(x, y))
                .collect();
            assert!(inside.contains(&f.ink), "{id} {s:?}: ink {}", f.ink);
            assert!(inside.contains(&f.shade), "{id} {s:?}: shade {}", f.shade);
        }
        if id == "symbiosis" {
            let ends =
                |f: &GlyphFace| (f.ground[0].clone(), f.ground[ch - 1].clone(), f.ink.clone());
            let w = |a: &str, b: &str| (a.to_owned(), b.to_owned(), "#FFFFFF".to_owned());
            assert_eq!(ends(&faces.normal), w("#504C47", "#3E3D3C"));
            assert_eq!(ends(&faces.hover), w("#C65500", "#964400"));
            assert_eq!(ends(&faces.down), w("#F18B00", "#D67100"));
            // Symbiosis draws no Disabled tab art: its Normal art shows.
            assert_eq!(faces.disabled, faces.normal);
        }
    }
}

/// `n` as a float (a count or a pixel index: far below 2^32).
fn real(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap())
}

/// The glyph's drawing (`communities-glyph.json`, the one the shell draws),
/// rasterised at `size` px: inside any of its polygons (even-odd each).
pub(super) fn glyph_mask(size: usize) -> Vec<bool> {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../src/components/skin-tree/communities-glyph.json"
    ))
    .unwrap();
    let view = json["viewBox"].as_f64().unwrap();
    let polys: Vec<Vec<(f64, f64)>> = ["ink", "shade"]
        .iter()
        .flat_map(|k| json[*k].as_array().unwrap().iter())
        .map(|poly| {
            poly.as_array()
                .unwrap()
                .iter()
                .map(|pt| (pt[0].as_f64().unwrap(), pt[1].as_f64().unwrap()))
                .collect()
        })
        .collect();
    let inside = |poly: &[(f64, f64)], px: f64, py: f64| {
        let mut odd = false;
        for i in 0..poly.len() {
            let (from, to) = (poly[i], poly[(i + 1) % poly.len()]);
            if (from.1 > py) != (to.1 > py)
                && px < from.0 + (py - from.1) * (to.0 - from.0) / (to.1 - from.1)
            {
                odd = !odd;
            }
        }
        odd
    };
    let scale = view / real(size);
    (0..size * size)
        .map(|i| {
            let px = (real(i % size) + 0.5) * scale;
            let py = (real(i / size) + 0.5) * scale;
            polys.iter().any(|poly| inside(poly, px, py))
        })
        .collect()
}

/// The shape of `mask` (`width` wide), cropped to its box and scaled with
/// its aspect kept into a `SIDE x SIDE` box, centred: the target pixel
/// centre `(2t + 1) / 2` maps to source `((2t + 1) m + box SIDE - SIDE m) /
/// 2 SIDE`, `m` the box's longer side, in whole numbers.
pub(super) fn normalised(mask: &[bool], width: usize) -> Vec<bool> {
    const SIDE: i64 = 32;
    let on: Vec<(usize, usize)> = (0..mask.len())
        .filter(|&i| mask[i])
        .map(|i| (i % width, i / width))
        .collect();
    let cells = usize::try_from(SIDE * SIDE).unwrap();
    if on.is_empty() {
        return vec![false; cells];
    }
    let left = on.iter().map(|p| p.0).min().unwrap();
    let right = on.iter().map(|p| p.0).max().unwrap();
    let top = on.iter().map(|p| p.1).min().unwrap();
    let bottom = on.iter().map(|p| p.1).max().unwrap();
    let wide = i64::try_from(right - left + 1).unwrap();
    let tall = i64::try_from(bottom - top + 1).unwrap();
    let long = wide.max(tall);
    let source = |target: i64, side: i64| {
        let n = (2 * target + 1) * long + side * SIDE - SIDE * long;
        (n >= 0)
            .then_some(n / (2 * SIDE))
            .filter(|&v| v < side)
            .and_then(|v| usize::try_from(v).ok())
    };
    (0..SIDE * SIDE)
        .map(|i| match (source(i % SIDE, wide), source(i / SIDE, tall)) {
            (Some(sx), Some(sy)) => mask[(top + sy) * width + left + sx],
            _ => false,
        })
        .collect()
}

/// Intersection over union of two same-size masks.
pub(super) fn iou(one: &[bool], other: &[bool]) -> f64 {
    let both = one.iter().zip(other).filter(|(p, q)| **p && **q).count();
    let either = one.iter().zip(other).filter(|(p, q)| **p || **q).count();
    if either == 0 {
        0.0
    } else {
        real(both) / real(either)
    }
}

/// The most two silhouettes may overlap, as intersection over union in a
/// common box, and still read as different symbols: below one half, the
/// overlap at which the PASCAL VOC benchmark first counts two shapes as
/// the same object (Everingham et al. 2010, §4.4). The three-person glyph
/// item 12c replaced overlaps Symbiosis's Friends icon (three figures) by
/// 0.56; the banner's largest overlap is 0.45, Symbiosis's Servers tower.
pub(super) const SAME_SYMBOL: f64 = 0.5;

/// The icon each strip neighbour of a clone draws, as a mask with its
/// width: an icon tab's icon (the plate rule, cropped to its icon box), a
/// knob stop's own pointer.
fn strip_icons(
    clone: &SkinNode,
    siblings: &[SkinNode],
    id: &str,
) -> Vec<(String, Vec<bool>, usize)> {
    let package = pack(id);
    let knob = matches!(clone.role, NodeRole::Knob(_));
    let stops: Vec<RgbaImage> = siblings
        .iter()
        .filter(|s| matches!(s.role, NodeRole::Knob(_)) && s.id != clone.id)
        .filter_map(|s| {
            state_frame(s, &package, RegionState::Normal)
                .unwrap()
                .map(|f| f.0)
        })
        .collect();
    let mut out = Vec::new();
    for sib in siblings.iter().filter(|s| s.id != clone.id) {
        if !matches!(sib.role, NodeRole::Tab(_) | NodeRole::Knob(_)) {
            continue;
        }
        let Some((frame, _, _)) = state_frame(sib, &package, RegionState::Normal).unwrap() else {
            continue;
        };
        let width = usize::try_from(frame.width()).unwrap();
        let shape = if knob {
            let others: Vec<RgbaImage> = stops
                .iter()
                .filter(|o| o.as_raw() != frame.as_raw())
                .cloned()
                .collect();
            let marked = mask(&frame, &Icon::Stops(siblings), &others);
            let Some(run) = largest_run(&marked, width) else {
                continue;
            };
            strokes(&frame, &marked, width, run)
        } else {
            let Some(found) = icon_box(&frame) else {
                continue;
            };
            let marked = mask(&frame, &Icon::Plate, &[]);
            strokes(&frame, &marked, width, found.map(usize::from))
        };
        out.push((sib.id.clone(), shape, width));
    }
    out
}

/// The strokes of the icon `marked` marks inside `bounds` (`[left, top,
/// width, height]`) of `frame` (`width` wide): its pixels split in two by
/// luma at Otsu's threshold (the split of least within-class variance),
/// the class whose mean is the farther from the box's other pixels (the
/// plate or cap under the icon) kept. Symbiosis's icons are light figures
/// on a dark backing square; the figures are the symbol, the square is not.
fn strokes(frame: &RgbaImage, marked: &[bool], width: usize, bounds: [usize; 4]) -> Vec<bool> {
    let [left, top, across, down] = bounds;
    let luma = |i: usize| {
        let px = frame
            .get_pixel(
                u32::try_from(i % width).unwrap(),
                u32::try_from(i / width).unwrap(),
            )
            .0;
        (2126 * u32::from(px[0]) + 7152 * u32::from(px[1]) + 722 * u32::from(px[2])) / 10000
    };
    let inside = |i: usize| {
        (left..left + across).contains(&(i % width)) && (top..top + down).contains(&(i / width))
    };
    let icon: Vec<usize> = (0..marked.len())
        .filter(|&i| marked[i] && inside(i))
        .collect();
    let rest: Vec<u32> = (0..marked.len())
        .filter(|&i| !marked[i] && inside(i))
        .map(luma)
        .collect();
    let values: Vec<u32> = icon.iter().map(|&i| luma(i)).collect();
    let mean = |v: &[u32]| v.iter().map(|&x| f64::from(x)).sum::<f64>() / real(v.len().max(1));
    let spread = |v: &[u32]| {
        let centre = mean(v);
        v.iter()
            .map(|&x| (f64::from(x) - centre).powi(2))
            .sum::<f64>()
    };
    let (_, cut) = (1..=255u32)
        .map(|c| {
            let (lo, hi): (Vec<u32>, Vec<u32>) = values.iter().partition(|&&v| v < c);
            (spread(&lo) + spread(&hi), c)
        })
        .fold((f64::MAX, 0), |best, x| if x.0 < best.0 { x } else { best });
    let (lo, hi): (Vec<u32>, Vec<u32>) = values.iter().partition(|&&v| v < cut);
    let ground = mean(&rest);
    let keep_hi = (mean(&hi) - ground).abs() >= (mean(&lo) - ground).abs() || lo.is_empty();
    let mut out = vec![false; marked.len()];
    for (&i, &v) in icon.iter().zip(&values) {
        out[i] = (v >= cut) == keep_hi;
    }
    out
}

/// The Communities glyph is no symbol of the strip it joins: its
/// silhouette overlaps no neighbour's icon by [`SAME_SYMBOL`] or more,
/// both scaled into one box. Before item 12c the glyph was three people,
/// Symbiosis's Friends icon again.
#[test]
fn the_glyph_differs_from_every_strip_icon() {
    let all = layouts();
    let glyph = normalised(&glyph_mask(96), 96);
    let mut compared = 0;
    for (id, n, siblings) in every_clone(&all) {
        for (other, shape, width) in strip_icons(&n, &siblings, id) {
            let overlap = iou(&glyph, &normalised(&shape, width));
            assert!(
                overlap < SAME_SYMBOL,
                "{id}: the glyph overlaps {other}'s icon by {overlap:.2}"
            );
            compared += 1;
        }
    }
    // Symbiosis's six tabs and Combat's other three knob faces.
    assert!(compared >= 8, "{compared} icons compared");
}

/// A knob clone's face is its own (item 12c): the copied face is the last
/// view's stop (Combat's `c_knob_03`, its pointer at the Files dot, in
/// Normal and down), so before item 12c the Communities stop looked
/// exactly like Files and the caption above the dial showed nothing (no
/// fourth `[ConsoleText]` caption for the views' fourth page). Now its
/// label's cover holds the copied pointer, which the glyph replaces, and
/// every console label paged by the views' group names Communities on its
/// page.
#[test]
fn a_knob_clone_covers_the_copied_pointer_and_its_caption_names_it() {
    let mut knobs = 0;
    for b in &builtin::PACKS {
        let layout = main_of(b.id);
        let package = pack(b.id);
        for root in roots(&layout) {
            let mut found = Vec::new();
            glyphs(root, &mut found);
            let mut all = Vec::new();
            collect(root, &mut all);
            for (n, siblings) in found.iter().filter(|(n, _)| n.role == NodeRole::Knob(C)) {
                knobs += 1;
                let donor = siblings
                    .iter()
                    .find(|s| format!("{}.Communities", s.id) == n.id)
                    .unwrap();
                let donor_face = state_frame(donor, &package, RegionState::Normal)
                    .unwrap()
                    .unwrap();
                let others: Vec<RgbaImage> = siblings
                    .iter()
                    .filter(|s| {
                        s.id != donor.id && s.id != n.id && matches!(s.role, NodeRole::Knob(_))
                    })
                    .filter_map(|s| {
                        state_frame(s, &package, RegionState::Normal)
                            .unwrap()
                            .map(|f| f.0)
                    })
                    .collect();
                let w = donor_face.0.width() as usize;
                let pointer = largest_run(&mask(&donor_face.0, &Icon::Stops(siblings), &others), w)
                    .expect("the donor's pointer");
                let [px, py, pw, ph] = pointer;
                let [cx, cy, cw, ch] = n.label.as_ref().unwrap().cover.unwrap().map(usize::from);
                assert!(
                    cx <= px && cy <= py && px + pw <= cx + cw && py + ph <= cy + ch,
                    "{}: pointer {pointer:?} outside the cover",
                    b.id
                );
            }
            let views = all.iter().find(|v| v.role == NodeRole::Views);
            for console in all.iter().filter(|c| c.role == NodeRole::ConsoleLabel) {
                let Some(views) = views.filter(|v| v.control_group == console.control_group) else {
                    continue;
                };
                let page = views
                    .children
                    .iter()
                    .position(|v| v.role == NodeRole::View(C))
                    .unwrap();
                assert_eq!(
                    console.children.get(page).map(|c| c.role),
                    Some(NodeRole::ViewTitle(C)),
                    "{}: {}'s caption on the Communities page",
                    b.id,
                    console.id
                );
            }
        }
    }
    assert_eq!(knobs, 1, "Combat's knob");
}

fn collect<'a>(nodes: &'a [SkinNode], out: &mut Vec<&'a SkinNode>) {
    for n in nodes {
        out.push(n);
        collect(&n.children, out);
    }
}

/// T12: every Communities clone's cover, a glyph's or a copied word's,
/// takes the copied art's faces, so neither the cover nor the words are the
/// theme's paint (before item 12c a worded cover was `bg.secondary` under
/// `accent.text` or the normal-only measured word colour in every state).
/// xSLIMFIRE's word turns `#FF0000` down, as its Files art does.
#[test]
fn every_covered_clone_wears_its_donors_faces() {
    let all = layouts();
    let covered = every_covered(&all);
    let ids: Vec<&str> = covered.iter().map(|(p, _)| *p).collect();
    assert_eq!(
        ids,
        [
            "symbiosis",
            "combat",
            "total-chaos",
            "xslimfire",
            "alloy",
            "xglow"
        ],
        "the covered clones"
    );
    for (id, n) in &covered {
        let faces = n.label.as_ref().and_then(|l| l.faces.as_ref());
        assert!(faces.is_some(), "{id} {}: a cover with no faces", n.id);
    }
    let xslimfire = &covered.iter().find(|(p, _)| *p == "xslimfire").unwrap().1;
    let faces = xslimfire.label.as_ref().unwrap().faces.as_ref().unwrap();
    assert_eq!(
        (faces.normal.ink.as_str(), faces.down.ink.as_str()),
        ("#0264B4", "#FF0000")
    );
}
