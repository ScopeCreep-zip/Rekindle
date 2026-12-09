//! The Communities glyph is its own symbol on every built-in strip it joins
//! (item 12c; owner and lead 2026-12-03: the old three-person glyph repeated
//! Friends, and the clan banner that replaced it still shared 0.45 of its
//! silhouette with Symbiosis's Servers tower).
//!
//! Each strip icon is separated from its plate (Otsu's split, [`strokes`]);
//! it and the glyph are cropped to their boxes and scaled with their aspect
//! kept into one 32 x 32 box ([`normalised`]), so both measures below are
//! blind to where a shape sits and how large it is drawn:
//!
//! - **overlap**, intersection over union of the two silhouettes ([`iou`]);
//! - **outline distance**, the symmetric mean Chamfer distance between the
//!   two outlines, in box sides ([`chamfer`]). Overlap alone rewards any
//!   sparse drawing (a few thin strokes overlap nothing); the outline
//!   distance does not, since a sparse drawing's strokes still lie near the
//!   other shape's edges unless the two outlines really differ.
//!
//! The bar is calibrated against the strip itself ([`Strip`]), never a
//! constant picked to pass: the glyph must be at least as distinct from
//! every icon of a strip as that strip's own icons are from each other.

use std::fmt::Write as _;

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::RegionState;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};

use super::super::cover::{icon_box, state_frame};
use super::super::test_support::pack;
use super::tests::{every_clone, layouts};
use super::{largest_run, mask, Icon};

/// `n` as a float (a count or a pixel index: far below 2^32).
pub(super) fn real(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap())
}

/// A drawing: its view box and its layered polygons.
pub(super) type Drawing = ([f64; 4], Vec<(&'static str, Vec<(f64, f64)>)>);

/// The drawing's view box (`[left, top, width, height]` in its own units,
/// the box the shell's `<svg>` fits to its cover) and its polygons, each
/// with its layer (`ink`, `shade`): `communities-glyph.json`, the drawing
/// the shell renders, read as data.
pub(super) fn drawing() -> Drawing {
    let json: serde_json::Value = serde_json::from_str(GLYPH_JSON).unwrap();
    let view = json["viewBox"].as_array().unwrap();
    let view = [0, 1, 2, 3].map(|i| view[i].as_f64().unwrap());
    let polys = ["ink", "shade"]
        .into_iter()
        .flat_map(|k| json[k].as_array().unwrap().iter().map(move |p| (k, p)))
        .map(|(k, poly)| {
            let points = poly
                .as_array()
                .unwrap()
                .iter()
                .map(|pt| (pt[0].as_f64().unwrap(), pt[1].as_f64().unwrap()))
                .collect();
            (k, points)
        })
        .collect();
    (view, polys)
}

/// The drawing's text, as the shell imports it.
pub(super) const GLYPH_JSON: &str =
    include_str!("../../../../src/components/skin-tree/communities-glyph.json");

/// `polys` rasterised over the view box `view` at `cols` square pixels
/// across, as the shell's `<svg>` fits it: a pixel is on where its centre
/// is inside any polygon (even-odd each). Returns the mask and its rows.
pub(super) fn raster(view: [f64; 4], polys: &[&[(f64, f64)]], cols: usize) -> (Vec<bool>, usize) {
    let [left, top, wide, tall] = view;
    let scale = wide / real(cols);
    let rows = (1..=4 * cols)
        .find(|&r| real(r) * scale >= tall - 1e-9)
        .unwrap();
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
    let mask = (0..cols * rows)
        .map(|i| {
            let px = left + (real(i % cols) + 0.5) * scale;
            let py = top + (real(i / cols) + 0.5) * scale;
            polys.iter().any(|poly| inside(poly, px, py))
        })
        .collect();
    (mask, rows)
}

/// The whole glyph rasterised `cols` pixels across, with its rows.
pub(super) fn glyph_mask(cols: usize) -> (Vec<bool>, usize) {
    let (view, polys) = drawing();
    let shapes: Vec<&[(f64, f64)]> = polys.iter().map(|(_, p)| p.as_slice()).collect();
    raster(view, &shapes, cols)
}

/// `mask` (`width` wide) as rows of `#` (on) and `.` (off).
pub(super) fn grid(mask: &[bool], width: usize) -> String {
    mask.chunks(width)
        .map(|row| row.iter().map(|&on| if on { '#' } else { '.' }).collect())
        .collect::<Vec<String>>()
        .join("\n")
}

/// The shape of `mask` (`width` wide), cropped to its box and scaled with
/// its aspect kept into a `SIDE x SIDE` box, centred: the target pixel
/// centre `(2t + 1) / 2` maps to source `((2t + 1) m + box SIDE - SIDE m) /
/// 2 SIDE`, `m` the box's longer side, in whole numbers.
fn normalised(mask: &[bool], width: usize) -> Vec<bool> {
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

/// The side of the common box.
const SIDE: usize = 32;

/// Intersection over union of two same-size masks.
fn iou(one: &[bool], other: &[bool]) -> f64 {
    let both = one.iter().zip(other).filter(|(p, q)| **p && **q).count();
    let either = one.iter().zip(other).filter(|(p, q)| **p || **q).count();
    if either == 0 {
        0.0
    } else {
        real(both) / real(either)
    }
}

/// The outline of a normalised mask: its on cells with a 4-neighbour off
/// or outside the box.
fn outline(m: &[bool]) -> Vec<(usize, usize)> {
    let on = |x: usize, y: usize, dx: isize, dy: isize| match (
        x.checked_add_signed(dx),
        y.checked_add_signed(dy),
    ) {
        (Some(x), Some(y)) if x < SIDE && y < SIDE => m[y * SIDE + x],
        _ => false,
    };
    (0..SIDE * SIDE)
        .filter(|&i| m[i])
        .map(|i| (i % SIDE, i / SIDE))
        .filter(|&(x, y)| !(on(x, y, -1, 0) && on(x, y, 1, 0) && on(x, y, 0, -1) && on(x, y, 0, 1)))
        .collect()
}

/// The symmetric mean Chamfer distance between two normalised masks'
/// outlines (Barrow et al. 1977; Borgefors 1988): the mean, over each
/// outline's cells, of the Euclidean distance to the nearest cell of the
/// other outline, averaged both ways and divided by the box's side, so 0 is
/// the same outline and 0.1 means the outlines lie 3.2 cells apart on
/// average. Unlike overlap it is not lowered by drawing with thin strokes.
fn chamfer(one: &[bool], other: &[bool]) -> f64 {
    let (a, b) = (outline(one), outline(other));
    let mean_nearest = |from: &[(usize, usize)], to: &[(usize, usize)]| {
        let sum: f64 = from
            .iter()
            .map(|p| {
                to.iter()
                    .map(|q| real(p.0.abs_diff(q.0)).hypot(real(p.1.abs_diff(q.1))))
                    .fold(f64::MAX, f64::min)
            })
            .sum();
        sum / real(from.len().max(1))
    };
    f64::midpoint(mean_nearest(&a, &b), mean_nearest(&b, &a)) / real(SIDE)
}

/// One strip the glyph joins, its icons normalised and its bar measured
/// from them.
///
/// Icons drawn identically (Combat's `Knob02` and `Knob04` share one face)
/// are one symbol, counted once: a pair of copies measures nothing.
///
/// - **`overlap_bar`**: the least overlap between any two of the strip's
///   icons, its two most different symbols. The glyph's overlap with every
///   icon must be below it, so the glyph shares less silhouette with any
///   icon than even the strip's least alike pair share with each other.
///   Built-ins today: Symbiosis 0.178 (Friends against Files), Combat 0.109
///   (`Knob01` against `Knob03`, its pointer at the two far dots).
/// - **`outline_bar`**: each icon's outline distance to its nearest
///   neighbour in the strip, the largest of these: how far the strip's most
///   isolated icon stands from the rest. The glyph's distance to its
///   nearest icon must exceed it, so the glyph is more isolated than any
///   icon of the strip is. This is at least the strip's least distance
///   between two icons, so it is the stricter reading of "as distinct as
///   the strip's icons are from each other". Built-ins today: Symbiosis
///   0.0569 (Chat Rooms's nearest, Pictures), least pair 0.0397 (Files and
///   Pictures); Combat 0.1121 (every pointer's nearest), least pair the
///   same.
///
/// Before this bar the glyph was held only below [`SAME_SYMBOL`] overlap;
/// the clan banner's worst was 0.446 overlap with Servers and 0.0820
/// outline distance to Combat's `Knob03`, failing both strips.
struct Strip {
    pack: &'static str,
    icons: Vec<(String, Vec<bool>)>,
    overlap_bar: f64,
    outline_bar: f64,
}

/// The ceiling no bar may exceed, whatever a strip's own icons: two
/// silhouettes overlapping by one half or more are the same object in the
/// PASCAL VOC benchmark (Everingham et al. 2010, §4.4).
const SAME_SYMBOL: f64 = 0.5;

impl Strip {
    fn measure(pack: &'static str, found: Vec<(String, Vec<bool>, usize)>) -> Self {
        let mut icons: Vec<(String, Vec<bool>)> = Vec::new();
        for (name, shape, width) in found {
            let shape = normalised(&shape, width);
            if icons.iter().all(|(_, other)| *other != shape) {
                icons.push((name, shape));
            }
        }
        assert!(icons.len() >= 2, "{pack}: {} distinct icons", icons.len());
        let mut overlap_bar = SAME_SYMBOL;
        let mut outline_bar = 0.0_f64;
        for (i, (_, one)) in icons.iter().enumerate() {
            let mut nearest = f64::MAX;
            for (j, (_, other)) in icons.iter().enumerate().filter(|(j, _)| *j != i) {
                if j > i {
                    overlap_bar = overlap_bar.min(iou(one, other));
                }
                nearest = nearest.min(chamfer(one, other));
            }
            outline_bar = outline_bar.max(nearest);
        }
        Self {
            pack,
            icons,
            overlap_bar,
            outline_bar,
        }
    }
}

/// The Communities glyph is no symbol of any strip it joins, on every
/// built-in: below each strip's overlap bar against every icon and beyond
/// its outline bar from every icon ([`Strip`]). A failure prints every
/// pack's, every icon's measures.
#[test]
fn the_glyph_differs_from_every_strip_icon() {
    let all = layouts();
    let glyph = normalised(&glyph_mask(96).0, 96);
    let strips: Vec<Strip> = every_clone(&all)
        .into_iter()
        .map(|(id, n, siblings)| Strip::measure(id, strip_icons(&n, &siblings, id)))
        .collect();
    let mut table =
        String::from("pack       icon                 overlap (bar)    outline (bar)\n");
    let mut failed = Vec::new();
    for strip in &strips {
        for (name, icon) in &strip.icons {
            let (overlap, apart) = (iou(&glyph, icon), chamfer(&glyph, icon));
            let ok = overlap < strip.overlap_bar && apart > strip.outline_bar;
            writeln!(
                table,
                "{:<10} {name:<20} {overlap:.3} (<{:.3})  {apart:.4} (>{:.4}){}",
                strip.pack,
                strip.overlap_bar,
                strip.outline_bar,
                if ok { "" } else { "  FAIL" }
            )
            .unwrap();
            if !ok {
                failed.push(format!("{} {name}", strip.pack));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "the glyph is too like {failed:?}\n{table}"
    );
    let packs: Vec<&str> = strips.iter().map(|s| s.pack).collect();
    assert_eq!(packs, ["symbiosis", "combat"], "the strips the glyph joins");
    // Symbiosis's six tabs and Combat's three distinct knob faces.
    let compared: usize = strips.iter().map(|s| s.icons.len()).sum();
    assert_eq!(compared, 9, "{table}");
}
