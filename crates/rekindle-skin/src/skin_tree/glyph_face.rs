//! The faces of a glyph label (item 12c, owner 2026-12-03: the Host's
//! drawing meshes with the skin as Xfire's own art did): the cover that
//! hides a copied icon and the glyph drawn there take, in each state the
//! node draws (normal, hover, down, disabled), the colours of the copied
//! art in that state. Symbiosis's Videos plate is `#504C47` to `#3E3D3C`
//! in Normal, `#C65500` to `#964400` on hover and `#F18B00` to `#D67100`
//! down, its clapperboard white in all three; the Communities clone's
//! cover and glyph follow it, never a theme constant.
//!
//! Which pixels of a frame are the copied icon is the node's role's
//! ([`Icon`]):
//!
//! - **An icon button** ([`Icon::Plate`]): what stands off its row's
//!   ground and does not reach the art's edge ([`super::cover`]'s rule),
//!   read in each state's own frame.
//! - **A baked word** ([`Icon::Word`], a worded tab clone's cover, which
//!   [`super::label_style`] measured as the copied word's ink box): what
//!   stands off its row's commonest colour.
//! - **A knob stop** ([`Icon::Stops`]): the part of its face that moves
//!   between the dial's stops, the pointer (Combat's `c_knob_01`-`03`: one
//!   dial drawn three times, its pointer at each of three dots). A pixel is
//!   the stop's own icon where its face differs visibly
//!   ([`super::disabled::visibly_differs`]) from every other stop's face
//!   there, so another stop's pointer, where this face shows the bare cap,
//!   is not this face's; the cover is the box of the largest 8-connected
//!   run of such pixels (the pointer, not the faint highlight shifts of a
//!   dial rendered at three angles).
//!
//! In each state's frame, inside the cover:
//!
//! - **the ground** of each row is, on an icon button, the row's ground as
//!   [`super::cover::row_ground`] reads it for the icon's box (the plate's
//!   flank: Symbiosis's `#504C47` at row 15 to `#3E3D3C` at row 31); under
//!   a word, and on a knob, whose flanks are the console around the dial,
//!   the commonest
//!   colour of the row's pixels inside the cover that are not the stop's
//!   pointer (the cap the pointer turns on), else the flank;
//! - **the ink** is the commonest colour of the icon pixels standing
//!   farthest off their row's ground (the farthest quarter by channel
//!   distance, as [`super::label_style`] takes a word's core: an
//!   antialiased word's edge pixels outnumber its core), a tie to the
//!   farther; **the shade** the commonest of the rest (its edge and
//!   shading), the ink where there is no rest;
//! - a state whose frame shows no icon in the cover keeps the Normal
//!   face's ink and shade over its own ground.
//!
//! A state the pack draws no art for shows its Normal frame
//! ([`super::cover::state_frame`]), so its face is the Normal one, as the
//! art under it is.

use std::collections::HashMap;

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::{RegionState, SkinError};
use rekindle_types::dto::skin_tree::{GlyphFace, GlyphFaces, NodeRole, SkinNode};

use super::cover::{edge_connected, frame_of, row_ground, seen, state_piece, ICON_TOLERANCE};
use super::disabled::visibly_differs;
use crate::package::Package;

/// The states a glyph label's node draws, as the stylesheet maps them
/// (`:hover`, `:active`, `[data-state="disabled"]`, `[data-selected]`,
/// [`super::css`]).
pub const STATES: [RegionState; 5] = [
    RegionState::Normal,
    RegionState::Hover,
    RegionState::Down,
    RegionState::Disabled,
    RegionState::Selected,
];

/// How a node's copied icon is found in a frame (see the module doc).
pub enum Icon<'a> {
    /// An icon button's art.
    Plate,
    /// A tab's baked word (xSLIMFIRE's "Files"): what stands off its row's
    /// commonest colour ([`super::label_style`]'s ground: a word is a few
    /// pixels of its row).
    Word,
    /// A knob stop's face, among its dial's other stops.
    Stops(&'a [SkinNode]),
}

/// A frame and where it sits in its node's box.
type Placed = (RgbaImage, i32, i32);

/// The package's frames for one serve pass, each image decoded once.
pub struct FrameCache<'a, 'p> {
    package: &'a Package<'p>,
    decoded: HashMap<String, RgbaImage>,
}

impl<'a, 'p> FrameCache<'a, 'p> {
    #[must_use]
    pub fn new(package: &'a Package<'p>) -> Self {
        Self {
            package,
            decoded: HashMap::new(),
        }
    }

    /// The package the frames are read from.
    #[must_use]
    pub const fn package(&self) -> &'a Package<'p> {
        self.package
    }

    /// `node`'s picture as drawn in `state`, and where it sits in its box
    /// ([`super::cover::state_piece`]).
    ///
    /// # Errors
    /// The image missing from the package or not decoding.
    pub fn placed(
        &mut self,
        node: &SkinNode,
        state: RegionState,
    ) -> Result<Option<Placed>, SkinError> {
        let Some((piece, dx, dy)) = state_piece(node, state) else {
            return Ok(None);
        };
        if !self.decoded.contains_key(&piece.image) {
            let Some(frame) = frame_of(piece, self.package, &node.id)? else {
                return Ok(None);
            };
            self.decoded.insert(piece.image.clone(), frame);
        }
        Ok(self.decoded.get(&piece.image).map(|f| (f.clone(), dx, dy)))
    }
}

/// Which pixels of `frame` (row-major) are the icon, by `icon`'s rule,
/// the other stops' faces in `state` given as `others`.
pub(super) fn mask(frame: &RgbaImage, icon: &Icon<'_>, others: &[RgbaImage]) -> Vec<bool> {
    let (w, h) = dims(frame);
    match icon {
        Icon::Plate => {
            let differs = super::cover::differing(frame);
            let edge = edge_connected(&differs, w, h);
            differs.iter().zip(&edge).map(|(d, e)| *d && !*e).collect()
        }
        Icon::Word => frame
            .rows()
            .flat_map(|r| {
                let row: Vec<[u8; 4]> = r.map(|p| seen(p.0)).collect();
                let ground = commonest(row.iter().map(|&p| (p, 0))).unwrap_or([0; 4]);
                row.into_iter().map(move |p| {
                    p[3] > 0
                        && p.iter()
                            .zip(ground)
                            .any(|(a, b)| a.abs_diff(b) > ICON_TOLERANCE)
                })
            })
            .collect(),
        Icon::Stops(_) => {
            let distinct: Vec<&RgbaImage> = others
                .iter()
                .filter(|o| o.dimensions() == frame.dimensions() && o.as_raw() != frame.as_raw())
                .collect();
            frame
                .enumerate_pixels()
                .map(|(x, y, p)| {
                    !distinct.is_empty()
                        && distinct
                            .iter()
                            .all(|o| visibly_differs(seen(p.0), seen(o.get_pixel(x, y).0)))
                })
                .collect()
        }
    }
}

fn dims(frame: &RgbaImage) -> (usize, usize) {
    (
        usize::try_from(frame.width()).unwrap_or(0),
        usize::try_from(frame.height()).unwrap_or(0),
    )
}

/// The box `[left, top, width, height]` of the largest 8-connected run of
/// `mask` in a `w`-wide image; `None` for an empty mask.
pub(super) fn largest_run(mask: &[bool], width: usize) -> Option<[usize; 4]> {
    let height = mask.len().checked_div(width).unwrap_or_default();
    let mut seen = vec![false; mask.len()];
    let mut best: Option<(usize, [usize; 4])> = None;
    for start in 0..mask.len() {
        if !mask[start] || seen[start] {
            continue;
        }
        let (mut count, mut bounds) = (0, [width, height, 0, 0]);
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(at) = stack.pop() {
            let (col, row) = (at % width, at / width);
            count += 1;
            bounds = [
                bounds[0].min(col),
                bounds[1].min(row),
                bounds[2].max(col),
                bounds[3].max(row),
            ];
            for (nx, ny) in neighbours(col, row, width, height) {
                let next = ny * width + nx;
                if mask[next] && !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        if best.is_none_or(|(most, _)| count > most) {
            best = Some((count, bounds));
        }
    }
    best.map(|(_, [left, top, right, bottom])| [left, top, right - left + 1, bottom - top + 1])
}

fn neighbours(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    (-1i64..=1)
        .flat_map(|dy| (-1i64..=1).map(move |dx| (dx, dy)))
        .filter(|&d| d != (0, 0))
        .filter_map(move |(dx, dy)| {
            let nx = usize::try_from(i64::try_from(x).ok()? + dx).ok()?;
            let ny = usize::try_from(i64::try_from(y).ok()? + dy).ok()?;
            (nx < w && ny < h).then_some((nx, ny))
        })
}

/// Runs `pass` on `layout`'s tree root and each popup's with one frame
/// cache over `package`, so each image decodes once per pass.
///
/// # Errors
/// The first error `pass` returns.
pub(super) fn each_root_cached(
    layout: &mut rekindle_types::dto::skin::WindowLayout,
    package: &Package<'_>,
    mut pass: impl FnMut(&mut [SkinNode], &mut FrameCache<'_, '_>) -> Result<(), SkinError>,
) -> Result<(), SkinError> {
    let mut frames = FrameCache::new(package);
    super::cover::each_root(layout, |root| pass(root, &mut frames))
}

/// The other stops' faces in `state`, beside `node` in `siblings`.
fn other_faces(
    node: &SkinNode,
    siblings: &[SkinNode],
    frames: &mut FrameCache<'_, '_>,
    state: RegionState,
) -> Result<Vec<RgbaImage>, SkinError> {
    let mut out = Vec::new();
    for s in siblings
        .iter()
        .filter(|s| s.id != node.id && matches!(s.role, NodeRole::Knob(_)))
    {
        if let Some((f, _, _)) = frames.placed(s, state)? {
            out.push(f);
        }
    }
    Ok(out)
}

/// The cover of a knob stop's copied pointer, in the node's box: the box
/// that holds every stop's pointer (the largest run of each stop's own
/// icon pixels, see the module doc), so the stop shows none of the
/// dial's pointers, only its glyph. Combat's three pointers sweep x 17-32,
/// y 20-28 of its 50 x 62 dial.
///
/// # Errors
/// A stop's picture missing from the package or not decoding.
pub(super) fn knob_cover(
    node: &SkinNode,
    siblings: &[SkinNode],
    frames: &mut FrameCache<'_, '_>,
) -> Result<Option<[u16; 4]>, SkinError> {
    let Some((own, dx, dy)) = frames.placed(node, RegionState::Normal)? else {
        return Ok(None);
    };
    let mut faces = vec![own];
    for s in siblings
        .iter()
        .filter(|s| s.id != node.id && matches!(s.role, NodeRole::Knob(_)))
    {
        if let Some((f, _, _)) = frames.placed(s, RegionState::Normal)? {
            if f.dimensions() == faces[0].dimensions()
                && !faces.iter().any(|g| g.as_raw() == f.as_raw())
            {
                faces.push(f);
            }
        }
    }
    let (width, _) = dims(&faces[0]);
    let icon = Icon::Stops(siblings);
    // [left, top, right, bottom], inclusive.
    let mut sweep: Option<[usize; 4]> = None;
    for (i, face) in faces.iter().enumerate() {
        let others: Vec<RgbaImage> = faces
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(_, f)| f.clone())
            .collect();
        if let Some([left, top, across, down]) = largest_run(&mask(face, &icon, &others), width) {
            let run = [left, top, left + across - 1, top + down - 1];
            sweep = Some(sweep.map_or(run, |was| {
                [
                    was[0].min(run[0]),
                    was[1].min(run[1]),
                    was[2].max(run[2]),
                    was[3].max(run[3]),
                ]
            }));
        }
    }
    let Some([left, top, right, bottom]) = sweep else {
        return Ok(None);
    };
    let at = |v: usize, by: i32| u16::try_from(i32::try_from(v).ok()? + by).ok();
    let side = |v: usize| u16::try_from(v).ok();
    Ok((|| {
        Some([
            at(left, dx)?,
            at(top, dy)?,
            side(right - left + 1)?,
            side(bottom - top + 1)?,
        ])
    })())
}

/// `#RRGGBB` of a pixel.
fn hex(p: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2])
}

/// The commonest colour of `pixels`, a tie to the larger key.
fn commonest(pixels: impl Iterator<Item = ([u8; 4], u8)>) -> Option<[u8; 4]> {
    let mut counts: HashMap<[u8; 4], (usize, u8)> = HashMap::new();
    for (p, d) in pixels {
        let e = counts.entry(p).or_insert((0, d));
        e.0 += 1;
        e.1 = e.1.max(d);
    }
    counts
        .into_iter()
        .max_by_key(|&(p, (count, d))| (count, d, p))
        .map(|(p, _)| p)
}

/// One state's ground rows and, when its frame shows an icon in the
/// cover, its ink and shade.
struct Measured {
    ground: Vec<[u8; 4]>,
    tones: Option<([u8; 4], [u8; 4])>,
}

/// The face of `frame` (placed at `dx, dy` in the node's box) in the
/// cover `[x, y, w, h]` of the node's box; `None` when the cover is not
/// inside the frame.
fn measure(
    placed: &Placed,
    cover: [u16; 4],
    icon_mask: &[bool],
    icon_kind: &Icon<'_>,
) -> Option<Measured> {
    let (frame, dx, dy) = placed;
    let (w, h) = dims(frame);
    let left = usize::try_from(i32::from(cover[0]) - dx).ok()?;
    let top = usize::try_from(i32::from(cover[1]) - dy).ok()?;
    let (across, down) = (usize::from(cover[2]), usize::from(cover[3]));
    if across == 0 || down == 0 || left + across > w || top + down > h {
        return None;
    }
    let rows: Vec<Vec<[u8; 4]>> = frame
        .rows()
        .map(|r| r.map(|p| seen(p.0)).collect())
        .collect();
    let mut ground = Vec::with_capacity(down);
    let mut ink: Vec<([u8; 4], u8)> = Vec::new();
    for (y, row) in rows.iter().enumerate().skip(top).take(down) {
        let icon = |x: &usize| icon_mask[y * w + *x];
        let g = match icon_kind {
            Icon::Plate => row_ground(row),
            Icon::Word | Icon::Stops(_) => commonest(
                (left..left + across)
                    .filter(|x| !icon(x))
                    .map(|x| (row[x], 0)),
            )
            .unwrap_or_else(|| row_ground(row)),
        };
        ground.push(g);
        // Every icon pixel is ink, whatever its distance: the mask chose it.
        for x in (left..left + across).filter(|x| icon(x) && row[*x][3] > 0) {
            let d = row[x]
                .iter()
                .zip(g)
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap_or(0);
            ink.push((row[x], d));
        }
    }
    ink.sort_by_key(|&(p, d)| (std::cmp::Reverse(d), p));
    let core = ink.len().div_ceil(4);
    let tones = commonest(ink[..core].iter().copied()).map(|core_ink| {
        let shade = commonest(ink[core..].iter().copied()).unwrap_or(core_ink);
        (core_ink, shade)
    });
    Some(Measured { ground, tones })
}

/// The faces of the glyph label on `node` whose cover is `cover`, in
/// each of [`STATES`]; `None` when its Normal frame shows no icon there.
///
/// # Errors
/// A picture missing from the package or not decoding.
pub(super) fn faces(
    node: &SkinNode,
    cover: [u16; 4],
    icon: &Icon<'_>,
    frames: &mut FrameCache<'_, '_>,
) -> Result<Option<GlyphFaces>, SkinError> {
    let mut measured = Vec::with_capacity(STATES.len());
    for state in STATES {
        let Some(placed) = frames.placed(node, state)? else {
            return Ok(None);
        };
        let others = match icon {
            Icon::Plate | Icon::Word => Vec::new(),
            Icon::Stops(siblings) => other_faces(node, siblings, frames, state)?,
        };
        let m = mask(&placed.0, icon, &others);
        let Some(face) = measure(&placed, cover, &m, icon) else {
            return Ok(None);
        };
        measured.push(face);
    }
    let Some((ink, shade)) = measured.first().and_then(|m| m.tones) else {
        return Ok(None);
    };
    // The Host draws its words and glyph in the ink, so it keeps WCAG's
    // floor on every ground row of each state (`super::glyph_ink`).
    let floor = super::glyph_ink::floor(matches!(icon, Icon::Word), cover[3]);
    let face = |m: &Measured, state: RegionState| {
        let (i, s) = m.tones.unwrap_or((ink, shade));
        let rgb = |p: [u8; 4]| [p[0], p[1], p[2]];
        let grounds: Vec<[u8; 3]> = m.ground.iter().map(|&g| rgb(g)).collect();
        let read = if super::glyph_ink::held(state) {
            super::glyph_ink::readable(rgb(i), &grounds, floor)
        } else {
            rgb(i)
        };
        GlyphFace {
            ground: m.ground.iter().map(|&g| hex(g)).collect(),
            ink: hex([read[0], read[1], read[2], i[3]]),
            shade: hex(s),
        }
    };
    let [normal, hover, down, disabled, selected] =
        [0, 1, 2, 3, 4].map(|i| face(&measured[i], STATES[i]));
    Ok(Some(GlyphFaces {
        normal,
        hover,
        down,
        disabled,
        selected,
    }))
}

#[cfg(test)]
#[path = "glyph_face_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "glyph_distinct_tests.rs"]
mod distinct_tests;

#[cfg(test)]
#[path = "glyph_motif_tests.rs"]
mod motif_tests;
