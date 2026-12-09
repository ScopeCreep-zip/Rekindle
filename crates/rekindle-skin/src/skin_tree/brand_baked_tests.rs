use std::collections::HashMap;

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_tree::{NodePieces, PieceSlot, SkinNode, SkinTree};

use super::{alike, bakes, composite, ink};
use crate::package::{self, Package};
use crate::skin_tree::brand::covers;
use crate::skin_tree::titles::{laid_window, place, popup_window};
use crate::{builtin, manifest, validate};

/// Every tree of a served or raw manifest with the box it is laid in at
/// the window's served minimum, keyed by window and popup.
fn trees(m: &rekindle_types::dto::skin::SkinManifest) -> Vec<(String, &SkinTree, [i32; 4])> {
    let mut out = Vec::new();
    for (w, layout) in &m.windows {
        let at = crate::skin_tree::target::window(layout);
        if let Some(t) = &layout.tree {
            out.push((format!("{w:?}"), t, laid_window(t.outsets, at)));
        }
        for (name, p) in &layout.popups {
            let at = popup_window(p, layout.min_height);
            out.push((
                format!("{w:?}/{name}"),
                &p.tree,
                laid_window(p.tree.outsets, at),
            ));
        }
    }
    out
}

/// `nodes` in paint order (each before its children, siblings by `z`)
/// with their boxes; `inside` under a covered node.
fn order<'a>(
    nodes: &'a [SkinNode],
    parent: [i32; 4],
    inside: bool,
    out: &mut Vec<(&'a SkinNode, [i32; 4], bool)>,
) {
    let mut sorted: Vec<&SkinNode> = nodes.iter().collect();
    sorted.sort_by_key(|n| n.z);
    for n in sorted {
        let at = place(n, parent);
        out.push((n, at, inside));
        order(&n.children, at, inside || covers(n), out);
    }
}

fn find<'a>(nodes: &'a [SkinNode], id: &str) -> Option<&'a SkinNode> {
    nodes
        .iter()
        .find_map(|n| (n.id == id).then_some(n).or_else(|| find(&n.children, id)))
}

/// What `painted` lays under the box `at`: each node's Normal art drawn
/// in its box, in order, clipped to `at`.
fn under(
    painted: &[(&SkinNode, [i32; 4], bool)],
    at: [i32; 4],
    package: &Package<'_>,
    frames: &mut HashMap<String, RgbaImage>,
) -> RgbaImage {
    let mut out = RgbaImage::new(u32::try_from(at[2]).unwrap(), u32::try_from(at[3]).unwrap());
    for (n, b, _) in painted {
        let Some(set) = n.paint_art().map(|a| &a.normal) else {
            continue;
        };
        let Some(img) = composite(set, b[2], b[3], package, frames).unwrap() else {
            continue;
        };
        for y in 0..img.height() {
            for x in 0..img.width() {
                let p = *img.get_pixel(x, y);
                if p.0[3] == 0 {
                    continue;
                }
                let wx = b[0] + i32::try_from(x).unwrap() - at[0];
                let wy = b[1] + i32::try_from(y).unwrap() - at[1];
                if let (Ok(ox), Ok(oy)) = (u32::try_from(wx), u32::try_from(wy)) {
                    if ox < out.width() && oy < out.height() {
                        out.put_pixel(ox, oy, p);
                    }
                }
            }
        }
    }
    out
}

/// Linux #83 (`app-alloy-chat-popup-Infoskin.png`, 145,25): no built-in
/// shows Xfire's mark under a branded box. For every box the brand pass
/// covers with the Rekindle mark (outermost), in every served window and
/// popup laid at its served minimum, the mark its node painted before
/// branding (the raw manifest's art, laid in the box) is not found in what
/// the served tree paints under it. Alloy's `XfireTopRow` corner baked the
/// swoosh under `InfoLogo`.
#[test]
fn no_builtin_paints_the_xfire_mark_under_a_branded_box() {
    let mut judged = 0;
    let mut found = Vec::new();
    for pack in &builtin::PACKS {
        let c = validate::run(pack.bytes).unwrap();
        let read = package::read(&c.bytes).unwrap();
        let raw = manifest::parse(&read).unwrap();
        let (served, made) = manifest::served_made(&read).unwrap();
        let with = read.with_images(&made);
        let mut frames = HashMap::new();
        let raw_trees = trees(&raw);
        for (key, tree, at) in trees(&served) {
            let from = if key.starts_with("Community")
                && !raw.windows.contains_key(&SkinWindow::Community)
            {
                crate::skin_tree::compose::source(&raw).map_or_else(
                    || key.clone(),
                    |source| key.replacen("Community", &format!("{source:?}"), 1),
                )
            } else {
                key.clone()
            };
            let Some((_, raw_tree, _)) = raw_trees.iter().find(|(k, _, _)| *k == from) else {
                continue;
            };
            let mut painted = Vec::new();
            order(&tree.root, at, false, &mut painted);
            for (i, (n, b, inside)) in painted.iter().enumerate() {
                if *inside || !covers(n) || b[2] <= 0 || b[3] <= 0 {
                    continue;
                }
                // The mark the node painted before branding.
                let Some(was) = find(&raw_tree.root, &n.id).and_then(SkinNode::paint_art) else {
                    continue;
                };
                let logo: &NodePieces = &was.normal;
                let Some(logo) = composite(logo, b[2], b[3], &read, &mut frames).unwrap() else {
                    continue;
                };
                let beneath = under(&painted[..i], *b, &with, &mut frames);
                let inked = ink(&logo);
                let (mut px, mut matched) = (0u32, 0u32);
                for ((x, y, lp), &inked) in logo.enumerate_pixels().zip(&inked) {
                    let up = beneath.get_pixel(x, y);
                    if !inked || up.0[3] < 128 {
                        continue;
                    }
                    px += 1;
                    matched += u32::from(alike(*lp, *up));
                }
                judged += 1;
                if bakes(matched, px) {
                    found.push(format!(
                        "{} {key}: {} at {b:?} has the mark under it ({matched} of {px} pixels)",
                        pack.id, n.id
                    ));
                }
            }
        }
    }
    assert!(judged > 0, "the built-ins brand mark nodes");
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_renamed_reencoded_backing_still_loses_its_baked_mark() {
    let alloy = builtin::PACKS
        .iter()
        .find(|pack| pack.id == "alloy")
        .unwrap();
    let canonical = validate::run(alloy.bytes).unwrap();
    let package = package::read(&canonical.bytes).unwrap();
    let mut raw = manifest::parse(&package).unwrap();
    let layout = raw.windows.get_mut(&SkinWindow::Chat).unwrap();
    let root = &mut layout.popups.get_mut("Infoskin").unwrap().tree.root;
    let backing = root
        .iter_mut()
        .find(|node| node.id == "XfireTopRow")
        .unwrap();
    backing.id = "Backing".into();
    let piece = backing
        .art
        .as_mut()
        .unwrap()
        .normal
        .get_mut(&PieceSlot::TopRight)
        .unwrap();
    let original = package.get(&piece.image).unwrap();
    let mut reencoded = original.to_vec();
    // Insert a PNG tEXt chunk before IEND without altering decoded pixels.
    let text = b"Comment\0fixture";
    let at = reencoded.len() - 12;
    let mut chunk = u32::try_from(text.len()).unwrap().to_be_bytes().to_vec();
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(text);
    chunk.extend_from_slice(&crc32fast::hash(&chunk[4..]).to_be_bytes());
    reencoded.splice(at..at, chunk);
    assert_ne!(original, reencoded);
    piece.image = "assets/renamed-backing.png".into();
    let assets = std::collections::BTreeMap::from([(piece.image.clone(), reencoded)]);
    let package = package.with_images(&assets);
    let draft = layout.clone();
    let marks = crate::skin_tree::brand::Marks::of([&draft], &package);
    let mut measured = crate::skin_tree::disabled::Measured::default();
    super::erase(layout, &marks, &package, &mut measured).unwrap();

    let root = &layout.popups["Infoskin"].tree.root;
    let backing = find(root, "Backing").unwrap();
    let served = &backing.art.as_ref().unwrap().normal[&PieceSlot::TopRight].image;
    assert!(
        measured.made.contains_key(served),
        "the backing kept its original pixels"
    );
}
