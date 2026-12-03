//! The cover of a glyph label (plan SK3, the contract with the shell): an
//! icon-strip Communities clone ([`super::place`]) copies the last tab's
//! art, icon and all (Symbiosis's `ButtonVideosTab`, a video camera's
//! clapperboard). Its label carries `cover: [x, y, w, h]`, the box of that
//! copied icon in the art, so the shell fills the box with the button's
//! ground and draws the Communities glyph there instead.
//!
//! The icon is what stands off the button's ground and does not reach the
//! art's edge:
//!
//! - each row's ground is the commonest colour of its outer quarters (an
//!   icon button centres its icon, so the flanks are ground even where
//!   the icon is wider than the plate it sits on: Symbiosis's 18 px
//!   clapper body against 16 px of plate in its row), so a plate graded
//!   top to bottom (Symbiosis's `#59534d` to `#3c3b3a`) is followed row
//!   by row;
//! - a pixel differs when a channel is more than [`ICON_TOLERANCE`] from its
//!   row's ground (gloss and anti-aliasing stay ground); every fully
//!   transparent pixel is one colour, whatever it stores, and a tie between
//!   colours goes to the row's end (Alloy's 48 px "XFIRE" fills half its
//!   flanks in its top and bottom rows, ground and word 12 px each);
//! - the differing pixels 4-connected to the art's edge are the frame (the
//!   window ground around a rounded plate, the plate's dark rim) and are
//!   dropped; the box of the rest is the icon.
//!
//! On Symbiosis's 46 x 48 `node-buttonvideostab.png` this is
//! `[14, 15, 18, 17]`, the clapperboard (its stick from row 15, its body
//! to row 31, x 14-31), the same box at every tolerance from 16 to 32 and
//! within a pixel on the hover and down art. Art with no such icon (the
//! box empty, or the icon touching the frame so the box would be the
//! whole art) serves no cover, and the clone shows its words: a glyph is
//! drawn only in place of a copied icon, in that icon's colours
//! ([`super::glyph_face`]). A knob stop's icon is its pointer
//! ([`super::glyph_face::knob_cover`]).

use std::collections::HashMap;

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::{RegionState, SkinError, SkinRule, WindowLayout};
use rekindle_types::dto::skin_tree::{
    NodeGlyph, NodePiece, NodeRole, NodeSpan, PieceSlot, SkinNode,
};

use crate::package::Package;

/// The largest channel difference from a row's ground that is still
/// ground: a tenth of the range, inside the band (16-32) where
/// Symbiosis's icon box holds still.
pub(crate) const ICON_TOLERANCE: u8 = 24;

/// The box of the icon in `image`, or `None` when it has none (see the
/// module doc).
pub(crate) fn icon_box(image: &RgbaImage) -> Option<[u16; 4]> {
    let width = usize::try_from(image.width()).ok()?;
    let height = usize::try_from(image.height()).ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let differs = differing(image);
    let frame = edge_connected(&differs, width, height);
    // [left, top, right, bottom], inclusive.
    let mut found: Option<[usize; 4]> = None;
    for (at, _) in differs
        .iter()
        .zip(&frame)
        .enumerate()
        .filter(|(_, (d, f))| **d && !**f)
    {
        let (col, row) = (at % width, at / width);
        found = Some(found.map_or([col, row, col, row], |[l, t, r, b]| {
            [l.min(col), t.min(row), r.max(col), b.max(row)]
        }));
    }
    let [left, top, right, bottom] = found?;
    if left == 0 && top == 0 && right + 1 == width && bottom + 1 == height {
        return None;
    }
    let side = |v: usize| u16::try_from(v).ok();
    Some([
        side(left)?,
        side(top)?,
        side(right - left + 1)?,
        side(bottom - top + 1)?,
    ])
}

/// What a pixel shows: a fully transparent pixel shows nothing whatever
/// colour it stores (Alloy's `node-filemenu.png` keeps stray colour under
/// zero alpha around its "XFIRE", which would otherwise differ from the
/// ground and join the word to the edge).
pub(crate) const fn seen(p: [u8; 4]) -> [u8; 4] {
    if p[3] == 0 {
        [0; 4]
    } else {
        p
    }
}

/// A row's ground: the commonest shown colour of its outer quarters, a tie
/// to the row's end (see the module doc).
pub(crate) fn row_ground(row: &[[u8; 4]]) -> [u8; 4] {
    let quarter = (row.len() / 4).max(1);
    let end = row.first().copied().unwrap_or_default();
    let mut counts: HashMap<[u8; 4], usize> = HashMap::new();
    let flanks = row
        .iter()
        .take(quarter)
        .chain(row.iter().rev().take(quarter));
    for colour in flanks {
        *counts.entry(*colour).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(colour, count)| (count, colour == end, colour))
        .map_or([0; 4], |(colour, _)| colour)
}

/// Whether `colour` stands off `ground` (a channel more than
/// [`ICON_TOLERANCE`] from it).
fn stands_off(colour: [u8; 4], ground: [u8; 4]) -> bool {
    colour
        .iter()
        .zip(ground)
        .any(|(a, b)| a.abs_diff(b) > ICON_TOLERANCE)
}

/// Each pixel's difference from its row's ground (row-major).
pub(crate) fn differing(image: &RgbaImage) -> Vec<bool> {
    let mut out = Vec::new();
    for pixels in image.rows() {
        let row: Vec<[u8; 4]> = pixels.map(|p| seen(p.0)).collect();
        let ground = row_ground(&row);
        out.extend(row.iter().map(|&colour| stands_off(colour, ground)));
    }
    out
}

/// The differing pixels 4-connected to the image's edge.
pub(super) fn edge_connected(differs: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut seen = vec![false; w * h];
    let mut stack: Vec<(usize, usize)> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| x == 0 || y == 0 || x + 1 == w || y + 1 == h)
        .collect();
    while let Some((x, y)) = stack.pop() {
        let i = y * w + x;
        if seen[i] || !differs[i] {
            continue;
        }
        seen[i] = true;
        if x > 0 {
            stack.push((x - 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
    seen
}

/// The node holding `n`'s one whole picture (its own Normal Middle, or a
/// child's), and where it sits in `n`'s `w x h` box.
fn holder(n: &SkinNode, w: i32, h: i32) -> Option<(&SkinNode, i32, i32)> {
    let own = n
        .art
        .as_ref()
        .is_some_and(|a| a.normal.len() == 1 && a.normal.contains_key(&PieceSlot::Middle));
    if own {
        return Some((n, 0, 0));
    }
    n.children.iter().find_map(|c| {
        let (cx, cw) = c.x.place(w);
        let (cy, ch) = c.y.place(h);
        holder(c, cw, ch).map(|(p, x, y)| (p, cx + x, cy + y))
    })
}

/// The piece of `node`'s one whole picture (a fixed box) drawn in
/// `state` (the holder's piece for that state, else its Normal one: a
/// state the pack draws no art for shows the Normal art), and where it
/// sits in the node's box; `None` when it has none.
pub(super) fn state_piece(node: &SkinNode, state: RegionState) -> Option<(&NodePiece, i32, i32)> {
    let (NodeSpan::Fixed { size: width, .. }, NodeSpan::Fixed { size: height, .. }) =
        (&node.x, &node.y)
    else {
        return None;
    };
    let (holder, dx, dy) = holder(node, i32::from(*width), i32::from(*height))?;
    let art = holder.art.as_ref()?;
    let piece = art
        .states
        .get(&state)
        .and_then(|set| set.get(&PieceSlot::Middle))
        .or_else(|| art.normal.get(&PieceSlot::Middle))?;
    Some((piece, dx, dy))
}

/// The first frame of [`state_piece`], and where it sits in the node's
/// box; `None` when the node has no such picture.
///
/// # Errors
/// The image missing from `package` or not decoding.
pub(super) fn state_frame(
    node: &SkinNode,
    package: &Package<'_>,
    state: RegionState,
) -> Result<Option<(RgbaImage, i32, i32)>, SkinError> {
    let Some((piece, dx, dy)) = state_piece(node, state) else {
        return Ok(None);
    };
    frame_of(piece, package, &node.id).map(|f| f.map(|f| (f, dx, dy)))
}

/// The first frame of `piece`'s image.
///
/// # Errors
/// The image missing from `package` or not decoding.
pub(super) fn frame_of(
    piece: &NodePiece,
    package: &Package<'_>,
    node: &str,
) -> Result<Option<RgbaImage>, SkinError> {
    let bytes = package.get(&piece.image).ok_or_else(|| {
        SkinError::new(
            piece.image.as_str(),
            SkinRule::MissingEntry {
                field: format!("{node}.art.normal.middle"),
            },
        )
    })?;
    let frames = crate::regions::frames(&piece.image, bytes)?;
    Ok(frames.into_iter().next())
}

/// The first frame of `node`'s one whole picture (a fixed box), and where
/// it sits in the node's box; `None` when it has none.
pub(super) fn picture_frame(
    node: &SkinNode,
    package: &Package<'_>,
) -> Result<Option<(RgbaImage, i32, i32)>, SkinError> {
    state_frame(node, package, RegionState::Normal)
}

/// The cover of a glyph label on `n` (a fixed box), from its picture.
fn cover_of(
    node: &SkinNode,
    frames: &mut super::glyph_face::Frames<'_, '_>,
) -> Result<Option<[u16; 4]>, SkinError> {
    let Some((frame, dx, dy)) = frames.placed(node, RegionState::Normal)? else {
        return Ok(None);
    };
    let Some([left, top, across, down]) = icon_box(&frame) else {
        return Ok(None);
    };
    let shift = |v: u16, by: i32| u16::try_from(i32::from(v) + by).ok();
    Ok(shift(left, dx)
        .zip(shift(top, dy))
        .map(|(left, top)| [left, top, across, down]))
}

fn walk(
    nodes: &mut [SkinNode],
    frames: &mut super::glyph_face::Frames<'_, '_>,
) -> Result<(), SkinError> {
    for i in 0..nodes.len() {
        if nodes[i].label.as_ref().is_some_and(|l| l.glyph.is_some()) {
            let n = &nodes[i];
            let knob = matches!(n.role, NodeRole::Knob(_));
            let icon = if knob {
                super::glyph_face::Icon::Stops(nodes)
            } else {
                super::glyph_face::Icon::Plate
            };
            let cover = if knob {
                super::glyph_face::knob_cover(n, nodes, frames)?
            } else {
                cover_of(n, frames)?
            };
            let communities = n
                .label
                .as_ref()
                .is_some_and(|l| l.glyph == Some(NodeGlyph::Communities));
            let faces = match cover {
                Some(c) if communities => super::glyph_face::faces(n, c, &icon, frames)?,
                _ => None,
            };
            if let Some(l) = nodes[i].label.as_mut() {
                // The Communities glyph stands in for a copied icon, in
                // that icon's colours; with no icon to replace (or none
                // measured) the clone shows its words instead.
                if communities && faces.is_none() {
                    l.glyph = None;
                    l.cover = None;
                } else {
                    l.cover = cover;
                }
                l.faces = faces;
            }
        }
        walk(&mut nodes[i].children, frames)?;
    }
    Ok(())
}

/// Sets the cover of every glyph label in `layout`'s tree and popups from
/// the package's art. Worded labels keep the cover [`super::place`] gave.
///
/// # Errors
/// A glyph label's picture missing from the package or not decoding.
pub fn glyphs(layout: &mut WindowLayout, package: &Package<'_>) -> Result<(), SkinError> {
    let mut frames = super::glyph_face::Frames::new(package);
    each_root(layout, |root| walk(root, &mut frames))
}

/// Runs `pass` on `layout`'s tree root and each popup's.
///
/// # Errors
/// The first error `pass` returns.
pub(crate) fn each_root(
    layout: &mut WindowLayout,
    mut pass: impl FnMut(&mut [SkinNode]) -> Result<(), SkinError>,
) -> Result<(), SkinError> {
    if let Some(tree) = layout.tree.as_mut() {
        pass(&mut tree.root[..])?;
    }
    for popup in layout.popups.values_mut() {
        pass(&mut popup.tree.root[..])?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "cover_tests.rs"]
mod tests;
