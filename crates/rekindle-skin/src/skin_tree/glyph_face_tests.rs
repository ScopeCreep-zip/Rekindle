//! Item 12c over every built-in: the Communities glyph's cover and glyph
//! take the copied art's colours in each state, and a knob clone's face is
//! its own. That the glyph is no symbol of its strip is
//! `glyph_distinct_tests.rs`'s, that it draws no figure
//! `glyph_motif_tests.rs`'s.

use rekindle_image::RgbaImage;
use rekindle_types::dto::skin::{RegionState, SkinWindow, WindowLayout};
use rekindle_types::dto::skin_tree::{GlyphFace, NodeGlyph, NodeRole, SkinNode, ViewKey};

use super::super::cover::state_frame;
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

fn rgb(h: &str) -> [u8; 3] {
    let bytes = u32::from_str_radix(h.trim_start_matches('#'), 16)
        .unwrap()
        .to_be_bytes();
    [bytes[1], bytes[2], bytes[3]]
}

/// Whether a face's ink keeps WCAG's floor on every ground row: a word's
/// (text, 4.5:1 below 24 px) or a glyph's (3:1).
fn reads(f: &GlyphFace, n: &SkinNode) -> bool {
    let label = n.label.as_ref().unwrap();
    let worded = label.glyph.is_none();
    let floor = super::super::glyph_ink::floor(worded, label.cover.unwrap()[3]);
    f.ground
        .iter()
        .all(|g| crate::colour::contrast(rgb(&f.ink), rgb(g)) >= floor)
}

/// Roles slice 2 item 3: every covered clone's ink reads on its ground in
/// every state, a word at 4.5:1 and a glyph at 3:1.
/// Fail-without: Total Chaos's Communities word took its Files art's ink,
/// about 1.3:1 on that art's ground in the Normal state.
#[test]
fn every_covered_clone_ink_reads_on_its_ground() {
    let all = layouts();
    let mut wrong = Vec::new();
    for (id, n) in every_covered(&all) {
        let faces = n.label.as_ref().unwrap().faces.as_ref().unwrap();
        for s in STATES
            .into_iter()
            .filter(|s| super::super::glyph_ink::held(*s))
        {
            let f = face(faces, s);
            if !reads(f, &n) {
                wrong.push(format!("{id} {s:?}: ink {} on {:?}", f.ink, f.ground));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The glyph clones of every built-in: `(pack, node, siblings)`.
pub(super) fn every_clone(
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

pub(super) fn layouts() -> Vec<(&'static str, WindowLayout)> {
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
            // The art's ink, or (under WCAG's floor) that ink at another
            // lightness, its hue kept (`glyph_ink`).
            let lab = |h: &str| crate::lightness::oklab(rgb(h));
            let ink_lab = lab(&f.ink);
            let kin = inside.iter().any(|p| {
                let art = lab(p);
                (art[1] - ink_lab[1]).abs() < 0.02 && (art[2] - ink_lab[2]).abs() < 0.02
            });
            assert!(
                inside.contains(&f.ink) || (kin && reads(f, &n)),
                "{id} {s:?}: ink {}",
                f.ink
            );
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
        ("#3587D9", "#FF0000")
    );
}
