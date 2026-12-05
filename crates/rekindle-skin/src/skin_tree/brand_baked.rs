//! Xfire's mark baked into the art under a branded box (CLAUDE.md "1:1
//! Xfire look, Rekindle brand": the Host covers the pack's art box). The
//! brand pass ([`super::brand`]) drops a logo node's own art and draws the
//! Rekindle mark on a transparent cover, so what is painted under the box
//! shows through, as the pack's logo sat on it. Some packs paint the mark
//! twice: in the logo node and again in the frame art beneath it. Alloy's
//! popup `Infoskin` lays `InfoLogo` (`xf-info-logo.gif`, 34 x 21, `JustX=RIGHT
//! X=20 Y=14`) over `XfireTopRow`'s top-right corner, `info-top-right.gif`,
//! which carries the same swoosh at the same place; with the logo's art
//! dropped the corner's swoosh showed beside the Rekindle mark (Linux #83,
//! `app-alloy-chat-popup-Infoskin.png` at 145,25).
//!
//! So before the brand pass, for each node showing the mark
//! ([`super::brand::Marks`]), the art painted under its box (every node
//! drawn before it: its ancestors and the lower siblings of each, by `z`
//! then order) is compared with the mark laid in the box, at the window's
//! served minimum, where every Host pass lays the tree. A piece copy whose
//! pixels under the mark's ink ([`ink`]: its opaque pixels less its plate)
//! match it (each channel within
//! [`ICON_TOLERANCE`], at least [`BAKED_SHARE`] of them) bakes the mark;
//! those pixels, grown by one for the anti-aliased rim, are filled from
//! their row's nearest unmarked pixels on each side (else the column's),
//! and the piece is served as that made copy. Only a piece drawn once is
//! edited: a repeated tile's edit would paint the hole in every copy. The
//! rest of the pack's art is served as authored.

use std::collections::{btree_map::Entry, BTreeMap};

use rekindle_image::{encode_png, DynamicImage, Rgba, RgbaImage};
use rekindle_types::dto::skin::{SkinError, SkinRule, WindowLayout};
use rekindle_types::dto::skin_tree::{NodeArt, NodePieces, SkinNode};

use super::brand::Marks;
use super::cover::ICON_TOLERANCE;
use super::disabled::{load, Measured};
use super::pieces;
use super::titles::{laid_window, place};
use crate::package::Package;

/// The share of the mark's opaque pixels a piece must match to bake it.
pub(crate) const BAKED_SHARE: (u32, u32) = (3, 4);

/// The fewest of the mark's opaque pixels a piece must lie under to be
/// judged: a corner a few pixels into the box is not the mark.
const BAKED_MIN_PIXELS: u32 = 16;

/// The name prefix of a made copy with the baked mark filled.
const MADE: &str = "served:brand/";

/// One node as painted: its id, its box in the window and its Normal set.
struct Painted<'a> {
    id: &'a str,
    at: [i32; 4],
    normal: &'a NodePieces,
    mark: bool,
}

/// `nodes` laid in `parent`, in paint order (each before its children,
/// siblings by `z`, then served order), into `out`; `inside` under a node
/// showing the mark (its cover is over them: no mark of their own is judged).
fn painted<'a>(
    nodes: &'a [SkinNode],
    parent: [i32; 4],
    inside: bool,
    marks: &Marks<'_>,
    out: &mut Vec<Painted<'a>>,
) {
    let mut order: Vec<&SkinNode> = nodes.iter().collect();
    order.sort_by_key(|n| n.z);
    for n in order {
        let at = place(n, parent);
        let mark = marks.shown_by(n);
        if let Some(art) = n.paint_art().filter(|a| !a.normal.is_empty()) {
            out.push(Painted {
                id: &n.id,
                at,
                normal: &art.normal,
                mark: mark && !inside,
            });
        }
        painted(&n.children, at, inside || mark, marks, out);
    }
}

/// The pixels `set` paints in a `w x h` box, decoded into `frames`.
fn composite(
    set: &NodePieces,
    w: i32,
    h: i32,
    package: &Package<'_>,
    frames: &mut std::collections::HashMap<String, RgbaImage>,
) -> Result<Option<RgbaImage>, SkinError> {
    let (Ok(cw), Ok(ch)) = (u32::try_from(w), u32::try_from(h)) else {
        return Ok(None);
    };
    if cw == 0 || ch == 0 {
        return Ok(None);
    }
    for p in set.values() {
        load(p, package, frames)?;
    }
    let mut out = RgbaImage::new(cw, ch);
    for c in pieces::draw(set, w, h) {
        let Some(src) = set.get(&c.slot).and_then(|p| frames.get(&p.image)) else {
            continue;
        };
        for y in 0..c.at[3] {
            for x in 0..c.at[2] {
                let (Ok(sx), Ok(sy)) = (u32::try_from(c.src.0 + x), u32::try_from(c.src.1 + y))
                else {
                    continue;
                };
                let (Ok(ox), Ok(oy)) = (u32::try_from(c.at[0] + x), u32::try_from(c.at[1] + y))
                else {
                    continue;
                };
                if let (Some(px), true) = (src.get_pixel_checked(sx, sy), ox < cw && oy < ch) {
                    if px.0[3] > 0 {
                        out.put_pixel(ox, oy, *px);
                    }
                }
            }
        }
    }
    Ok(Some(out))
}

/// Whether two opaque pixels are one colour within [`ICON_TOLERANCE`].
pub(crate) fn alike(a: Rgba<u8>, b: Rgba<u8>) -> bool {
    a.0[3] >= 128
        && b.0[3] >= 128
        && a.0[..3]
            .iter()
            .zip(&b.0[..3])
            .all(|(x, y)| x.abs_diff(*y) <= ICON_TOLERANCE)
}

/// The mark's ink in `logo`: its opaque pixels, less those of its plate
/// where it has one. A logo drawn on a plate (Symbiosis's `XfireLogo`, the
/// wordmark on a grey 121 x 37 plate; XGlow's `File` title on its dark band)
/// is ground at its edge: its ring of edge pixels is mostly opaque, and the
/// ring's commonest colour is the plate, not the mark (on a plain frame of
/// that grey the plate alone matched 3716 of 4477 pixels). A logo cut out on
/// transparency (Alloy's swoosh) is ink wherever it is opaque.
pub(crate) fn ink(logo: &RgbaImage) -> Vec<bool> {
    let (w, h) = (logo.width(), logo.height());
    let ring: Vec<Rgba<u8>> = logo
        .enumerate_pixels()
        .filter(|(x, y, _)| *x == 0 || *y == 0 || *x + 1 == w || *y + 1 == h)
        .map(|(_, _, p)| *p)
        .collect();
    let opaque: Vec<Rgba<u8>> = ring.iter().copied().filter(|p| p.0[3] >= 128).collect();
    let plate = (opaque.len() * 2 > ring.len())
        .then(|| {
            let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
            for p in &opaque {
                *counts.entry([p.0[0], p.0[1], p.0[2]]).or_default() += 1;
            }
            counts
                .into_iter()
                .max_by_key(|(_, n)| *n)
                .map(|(c, _)| Rgba([c[0], c[1], c[2], 255]))
        })
        .flatten();
    logo.pixels()
        .map(|p| p.0[3] >= 128 && plate.is_none_or(|g| !alike(*p, g)))
        .collect()
}

/// Whether `matched` of `under` mark pixels is a baked mark.
pub(crate) fn bakes(matched: u32, under: u32) -> bool {
    under >= BAKED_MIN_PIXELS && matched * BAKED_SHARE.1 >= under * BAKED_SHARE.0
}

/// `mask` grown by one pixel in each of the eight directions.
fn grown(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = mask.to_vec();
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] {
                continue;
            }
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    out[ny * w + nx] = true;
                }
            }
        }
    }
    out
}

/// The channel-wise blend of `a` and `b`, `t` of the way from `a` (in 256ths).
fn blend(a: Rgba<u8>, b: Rgba<u8>, t: u32, of: u32) -> Rgba<u8> {
    let mut out = [0u8; 4];
    for (i, o) in out.iter_mut().enumerate() {
        let v = (u32::from(a.0[i]) * (of - t) + u32::from(b.0[i]) * t + of / 2) / of;
        *o = u8::try_from(v).unwrap_or(u8::MAX);
    }
    Rgba(out)
}

/// `image` with the pixels of `mask` filled from their row's nearest
/// unmasked pixels on each side, else their column's (see the module doc).
pub(crate) fn fill(image: &mut RgbaImage, mask: &[bool]) {
    let (Ok(w), Ok(h)) = (
        usize::try_from(image.width()),
        usize::try_from(image.height()),
    ) else {
        return;
    };
    let src = image.clone();
    let px = |x: usize, y: usize| {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
            return Rgba([0, 0, 0, 0]);
        };
        *src.get_pixel(x, y)
    };
    let between =
        |a: Option<(usize, Rgba<u8>)>, b: Option<(usize, Rgba<u8>)>, at: usize| match (a, b) {
            (Some((ai, ap)), Some((bi, bp))) => {
                let of = u32::try_from(bi - ai).unwrap_or(1).max(1);
                Some(blend(ap, bp, u32::try_from(at - ai).unwrap_or(0), of))
            }
            (Some((_, p)), None) | (None, Some((_, p))) => Some(p),
            (None, None) => None,
        };
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] {
                continue;
            }
            let left = (0..x)
                .rev()
                .find(|&i| !mask[y * w + i])
                .map(|i| (i, px(i, y)));
            let right = (x + 1..w)
                .find(|&i| !mask[y * w + i])
                .map(|i| (i, px(i, y)));
            let row = between(left, right, x);
            let up = (0..y)
                .rev()
                .find(|&j| !mask[j * w + x])
                .map(|j| (j, px(x, j)));
            let down = (y + 1..h)
                .find(|&j| !mask[j * w + x])
                .map(|j| (j, px(x, j)));
            let filled = row.or_else(|| between(up, down, y));
            if let (Some(p), Ok(xx), Ok(yy)) = (filled, u32::try_from(x), u32::try_from(y)) {
                image.put_pixel(xx, yy, p);
            }
        }
    }
}

/// The edits one tree needs: for each painted node id, each original piece
/// image and its edited pixels.
type Edits = BTreeMap<(String, String), RgbaImage>;

/// Finds where `list`'s mark nodes lie over a piece that bakes the mark,
/// adding the filled pixels to `edits`.
fn find(
    list: &[Painted<'_>],
    package: &Package<'_>,
    measured: &mut Measured,
    edits: &mut Edits,
) -> Result<(), SkinError> {
    for (i, m) in list.iter().enumerate().filter(|(_, p)| p.mark) {
        let Some(logo) = composite(m.normal, m.at[2], m.at[3], package, &mut measured.frames)?
        else {
            continue;
        };
        let inked = ink(&logo);
        for under in &list[..i] {
            if under.mark || !super::validate::overlap(m.at, under.at) {
                continue;
            }
            let copies = pieces::draw(under.normal, under.at[2], under.at[3]);
            let mut unique = BTreeMap::new();
            for copy in &copies {
                unique
                    .entry(copy.slot)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some(copy));
            }
            for c in unique.into_values().flatten() {
                let (left, top) = (under.at[0] + c.at[0], under.at[1] + c.at[1]);
                let x0 = (m.at[0] - left).max(0);
                let y0 = (m.at[1] - top).max(0);
                let x1 = (m.at[0] + m.at[2] - left).min(c.at[2]);
                let y1 = (m.at[1] + m.at[3] - top).min(c.at[3]);
                if x0 >= x1 || y0 >= y1 {
                    continue;
                }
                let Some(piece) = under.normal.get(&c.slot) else {
                    continue;
                };
                load(piece, package, &mut measured.frames)?;
                let key = (under.id.to_owned(), piece.image.clone());
                let image = edits.get(&key).unwrap_or(&measured.frames[&piece.image]);
                let (Ok(iw), Ok(ih)) = (
                    usize::try_from(image.width()),
                    usize::try_from(image.height()),
                ) else {
                    continue;
                };
                let mut mask = vec![false; iw * ih];
                let (mut under_px, mut matched) = (0u32, 0u32);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (wx, wy) = (left + x, top + y);
                        let (Ok(lx), Ok(ly)) =
                            (u32::try_from(wx - m.at[0]), u32::try_from(wy - m.at[1]))
                        else {
                            continue;
                        };
                        let Some(lp) = logo.get_pixel_checked(lx, ly) else {
                            continue;
                        };
                        let at = usize::try_from(ly * logo.width() + lx).unwrap_or(usize::MAX);
                        if !inked.get(at).copied().unwrap_or(false) {
                            continue;
                        }
                        let (Ok(sx), Ok(sy)) =
                            (u32::try_from(c.src.0 + x), u32::try_from(c.src.1 + y))
                        else {
                            continue;
                        };
                        let Some(sp) = image.get_pixel_checked(sx, sy) else {
                            continue;
                        };
                        under_px += 1;
                        if alike(*lp, *sp) {
                            matched += 1;
                            if let (Ok(ux), Ok(uy)) = (usize::try_from(sx), usize::try_from(sy)) {
                                mask[uy * iw + ux] = true;
                            }
                        }
                    }
                }
                if !bakes(matched, under_px) {
                    continue;
                }
                let mut image = image.clone();
                fill(&mut image, &grown(&mask, iw, ih));
                edits.insert(key, image);
            }
        }
    }
    Ok(())
}

/// The name of a made copy: its pixels' content address.
fn name(image: &RgbaImage) -> String {
    let mut h = blake3::Hasher::new();
    h.update(&image.width().to_le_bytes());
    h.update(&image.height().to_le_bytes());
    h.update(image.as_raw());
    format!("{MADE}{}.png", h.finalize().to_hex())
}

/// Renames `old` to `new` in every set of `art`.
fn rename(art: &mut NodeArt, old: &str, new: &str) {
    let sets = std::iter::once(&mut art.normal)
        .chain(art.states.values_mut())
        .chain(art.refused.iter_mut());
    for set in sets {
        for p in set.values_mut() {
            if p.image == old {
                new.clone_into(&mut p.image);
            }
        }
    }
}

/// Serves each edit's made copy on its node.
fn apply(nodes: &mut [SkinNode], named: &BTreeMap<(String, String), String>) {
    for n in nodes {
        if let Some(art) = n.art.as_mut() {
            for ((id, old), new) in named {
                if *id == n.id {
                    rename(art, old, new);
                }
            }
        }
        apply(&mut n.children, named);
    }
}

/// Fills the mark baked under every mark node of `layout`'s tree and
/// popups (see the module doc), the made copies kept in `measured`.
///
/// # Errors
/// A piece missing from `package` or not decoding, or a copy not encoding.
pub fn erase(
    layout: &mut WindowLayout,
    marks: &Marks<'_>,
    package: &Package<'_>,
    measured: &mut Measured,
) -> Result<(), SkinError> {
    let at = super::target::window(layout);
    let min_height = layout.min_height;
    let mut trees: Vec<(&mut Vec<SkinNode>, [i32; 4])> = Vec::new();
    if let Some(tree) = layout.tree.as_mut() {
        let box_ = laid_window(tree.outsets, at);
        trees.push((&mut tree.root, box_));
    }
    for popup in layout.popups.values_mut() {
        let at = super::titles::popup_window(popup, min_height);
        let box_ = laid_window(popup.tree.outsets, at);
        trees.push((&mut popup.tree.root, box_));
    }
    for (root, box_) in trees {
        let mut list = Vec::new();
        painted(root, box_, false, marks, &mut list);
        let mut edits = Edits::new();
        find(&list, package, measured, &mut edits)?;
        let mut named = BTreeMap::new();
        for (key, image) in edits {
            let made = name(&image);
            if let Entry::Vacant(entry) = measured.made.entry(made.clone()) {
                let png = encode_png(&DynamicImage::ImageRgba8(image.clone())).map_err(|e| {
                    SkinError::new(
                        made.as_str(),
                        SkinRule::ImageDecode {
                            detail: e.to_string(),
                        },
                    )
                })?;
                entry.insert(png);
            }
            measured.frames.entry(made.clone()).or_insert(image);
            named.insert(key, made);
        }
        apply(root, &named);
    }
    Ok(())
}

#[cfg(test)]
#[path = "brand_baked_tests.rs"]
mod tests;
