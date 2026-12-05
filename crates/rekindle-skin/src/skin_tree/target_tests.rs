//! The served target box of a small interactive node (plan SK7, WCAG 2.2
//! SC 2.5.8): the node's own box is at least 24 x 24 around its art, or
//! the spacing exception holds; the `::before` hit area's promise (a 24 px
//! target) moved onto the node's box, where axe measures it.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};
use rekindle_types::dto::skin_action::{SkinAction, SkinEvent};
use rekindle_types::dto::skin_tree::{
    Edge, NodeRole, NodeTarget, SkinNode, SkinTree, TargetRule, WindowButtonKind,
};

use super::test_support::fixture_tree;
use super::tests::{acts, fixed, layout, n};
use super::{css, target, validate};
use crate::{builtin, images, manifest, package};

pub(super) fn button(id: &str, (x, y): (i16, i16), (w, h): (u16, u16)) -> SkinNode {
    acts(
        n(id, NodeRole::Button, fixed(x, w), fixed(y, h)),
        SkinEvent::Click,
        SkinAction::Minimize,
    )
}

/// A 200 x 300 window holding `root`, its targets set as the Host serves.
pub(super) fn laid(root: Vec<SkinNode>) -> WindowLayout {
    let mut l = layout(Some(fixture_tree(root)));
    target::nodes(&mut l);
    l
}

pub(super) fn target_of(l: &WindowLayout, id: &str) -> Option<NodeTarget> {
    let tree = l.tree.as_ref().unwrap();
    tree.root.iter().find(|n| n.id == id).unwrap().target
}

pub(super) fn sheet(l: &WindowLayout) -> String {
    css::tree_css(".f", l.tree.as_ref().unwrap(), l, &BTreeMap::new(), "x").unwrap()
}

#[test]
fn an_18_px_titlebar_button_serves_a_24_px_target_around_its_art() {
    let l = laid(vec![button("Close", (50, 10), (18, 18))]);
    assert_eq!(
        target_of(&l, "Close"),
        Some(NodeTarget {
            area: [-3, -3, 24, 24],
            art: [3, 3, 18, 18],
            rule: TargetRule::Size,
        })
    );
    let out = sheet(&l);
    // The node's own box is the 24 px target; the art stays 18 x 18 inside
    // it (a transparent border of the inset), and no pseudo-element.
    assert!(out.contains("[data-skin-node=\"Close\"] {\n    position: absolute; left: 50px; width: 18px; top: 10px; height: 18px; z-index: 0; box-sizing: border-box; margin: -3px -3px -3px -3px; border: solid transparent; border-width: 3px 3px 3px 3px; width: 24px; height: 24px;"), "{out}");
    assert!(!out.contains("\"Close\"]::before"), "{out}");
    // At the window's top-left corner it grows inward, the art at 0, 0.
    let l = laid(vec![button("Close", (0, 0), (18, 18))]);
    assert_eq!(
        target_of(&l, "Close").map(|t| (t.area, t.art)),
        Some(([0, 0, 24, 24], [0, 0, 18, 18]))
    );
    assert_eq!(
        validate::check("main", l.tree.as_ref().unwrap(), &l, &BTreeMap::new()),
        Ok(())
    );
}

#[test]
fn adjacent_small_buttons_never_overlap_and_each_meets_size_or_spacing() {
    // 6 px apart: each grows 3 px toward the other and they touch.
    let l = laid(vec![
        button("Min", (50, 10), (18, 18)),
        button("Close", (74, 10), (18, 18)),
    ]);
    let laid = target::targets(l.tree.as_ref().unwrap(), (200, 300));
    assert_eq!(laid[0].area, [47, 7, 24, 24]);
    assert_eq!(laid[1].area, [71, 7, 24, 24]);
    // 3 px from a 30 px button that never grows: the whole gap is its.
    let l = laid_pair((53, 10), (18, 18));
    assert_eq!(l[0].area, [30, 7, 24, 24]);
    assert_eq!(l[0].rule, TargetRule::Size);
    // 2 px from a 30 x 30 button's corner (2 px apart on both axes, cut on
    // x, the tie): 23 x 24, its 24 px circle clears the corner, so the
    // spacing exception holds.
    let corner = target::targets(
        &fixture_tree(vec![
            button("A", (30, 30), (18, 18)),
            button("B", (50, 50), (30, 30)),
        ]),
        (200, 300),
    );
    assert_eq!(corner[0].area, [27, 27, 23, 24]);
    assert_eq!(corner[0].rule, TargetRule::Spacing);
    assert!(!validate::overlap(corner[0].area, corner[1].area));
    // 2 px apart: each takes 1 px of the gap, where neither size nor
    // spacing holds, so each takes its 24 px from the free room on its far
    // side (plan SK15, `settle`); the boxes touch, never overlap.
    let tight = target::targets(
        &fixture_tree(vec![
            button("Min", (50, 10), (18, 18)),
            button("Close", (70, 10), (18, 18)),
        ]),
        (200, 300),
    );
    assert_eq!(tight[0].area, [45, 7, 24, 24]);
    assert_eq!(tight[1].area, [69, 7, 24, 24]);
    assert!(tight.iter().all(|t| t.rule == TargetRule::Size));
    assert!(!validate::overlap(tight[0].area, tight[1].area));
}

/// A small button at `at` beside a 30 x 40 button at x 0.
fn laid_pair(at: (i16, i16), size: (u16, u16)) -> Vec<target::Laid> {
    let tree = fixture_tree(vec![
        button("Big", (0, 0), (30, 40)),
        button("A", (at.0 - 20, at.1), size),
    ]);
    let mut l = target::targets(&tree, (200, 300));
    l.reverse();
    l
}

/// Every built-in's interactive nodes, per window and popup: no two target
/// boxes overlap, and every node meets size or spacing except the listed
/// `Short` ones (plan SK7: a pack-layout finding, pinned here with numbers
/// and reported to the lead, never hidden; a new or a fixed one fails).
#[test]
fn every_builtin_interactive_node_meets_size_or_spacing() {
    let mut short = Vec::new();
    let mut seen = 0;
    for b in builtin::PACKS {
        let package = package::read(b.bytes).unwrap();
        let m = manifest::served(&package).unwrap();
        images::validate(&package, &m).unwrap();
        for (window, l) in &m.windows {
            let mut trees = Vec::new();
            if let Some(t) = &l.tree {
                trees.push((String::new(), t, target::window(l)));
            }
            for (name, p) in &l.popups {
                let at = target::window(&super::popup::frame(p, l.min_height));
                trees.push((format!(" popup {name}"), &p.tree, at));
            }
            for (popup, tree, at) in trees {
                let laid = target::targets(tree, at);
                for g in target::grip_targets(tree, at, &laid) {
                    seen += 1;
                    // Plan SK11 lead decision: a drag area is no control
                    // (`Frame`, no 2.5.8 rule, never listed); a resize grip
                    // is one and takes the rule.
                    assert_eq!(
                        g.rule == TargetRule::Frame,
                        grip_edge(tree, &g.id).is_none(),
                        "{} {window:?}{popup}: {} {:?}",
                        b.id,
                        g.id,
                        g.rule
                    );
                    if g.rule == TargetRule::Short {
                        short.push(format!(
                            "{} {window:?}{popup}: {} art {:?} target {:?} (grip)",
                            b.id, g.id, g.art, g.area
                        ));
                    }
                }
                for (i, t) in laid.iter().enumerate() {
                    seen += 1;
                    for u in &laid[i + 1..] {
                        let o =
                            validate::overlap(t.area, u.area) && !validate::overlap(t.art, u.art);
                        assert!(
                            !o,
                            "{} {window:?}{popup}: {} {:?} overlaps {} {:?}",
                            b.id, t.id, t.area, u.id, u.area
                        );
                    }
                    if t.rule == TargetRule::Short {
                        short.push(format!(
                            "{} {window:?}{popup}: {} art {:?} target {:?}",
                            b.id, t.id, t.art, t.area
                        ));
                    }
                }
            }
        }
    }
    assert!(seen > 0, "no interactive node to check");
    // The reviewed findings (plan SK7): each line a node whose pack lays a
    // neighbour too close for 24 px and for the spacing exception.
    let got = short.join("\n") + "\n";
    assert_eq!(got, include_str!("goldens/targets-short.txt"), "{got}");
}

#[test]
fn a_caption_row_takes_two_full_targets_where_both_fit_around_the_art() {
    let mut min = button("min", (217, 0), (9, 5));
    min.role = NodeRole::WindowButton(WindowButtonKind::Minimize);
    let mut close = button("close", (228, 0), (9, 5));
    close.role = NodeRole::WindowButton(WindowButtonKind::Close);
    let title = n("title", NodeRole::ChatTitle, fixed(10, 235), fixed(15, 14));
    let tree = fixture_tree(vec![min, close, title]);
    let laid = target::targets(&tree, (255, 100));
    assert_eq!(laid.len(), 2);
    assert_eq!(laid[0].art, [217, 0, 9, 5]);
    assert_eq!(laid[1].art, [228, 0, 9, 5]);
    assert_eq!(laid[0].area[2..], [24, 24], "{laid:?}");
    assert_eq!(laid[1].area[2..], [24, 24], "{laid:?}");
    assert!(!validate::overlap(laid[0].area, laid[1].area));
}

/// Whether the shell marks `n` `data-skin-on` (`SkinTreeWindow.tsx`): a
/// pointer trigger of its own, or a role taking input.
fn shell_listens(n: &SkinNode) -> bool {
    n.triggers.iter().any(|t| t.on.pointer())
        || matches!(
            n.role,
            NodeRole::NameField
                | NodeRole::StatusText
                | NodeRole::StatusList
                | NodeRole::MenuBar
                | NodeRole::Views
                | NodeRole::View(_)
                | NodeRole::AdArea
                | NodeRole::InfoView
        )
}

/// Every node of `nodes` laid in `parent`: it, its box, its ancestors' ids.
fn laid_all<'a>(
    nodes: &'a [SkinNode],
    parent: [i32; 4],
    up: &[&'a str],
    out: &mut Vec<(&'a SkinNode, [i32; 4], Vec<&'a str>)>,
) {
    for n in nodes {
        let b = super::titles::place(n, parent);
        out.push((n, b, up.to_vec()));
        let mut path = up.to_vec();
        path.push(&n.id);
        laid_all(&n.children, b, &path, out);
    }
}

/// The box `tree`'s roots are laid in, in a `window` as the stylesheet
/// lays it ([`SkinTree::boxes`]): the window less the tree's outsets.
fn pack_box(tree: &SkinTree, (w, h): (i32, i32)) -> [i32; 4] {
    let o = tree.outsets;
    let (left, top) = (i32::from(o.left), i32::from(o.top));
    [
        left,
        top,
        w - left - i32::from(o.right),
        h - top - i32::from(o.bottom),
    ]
}

/// The served target boxes of `tree` (laid in `pack`, its outsets taken
/// off) that cover the centre of another listening node's art box shown
/// with it: a press there would land on the covering node (its target box
/// over its neighbour's art) or on a node that never listens.
fn covered(tree: &SkinTree, window: (i32, i32)) -> Vec<String> {
    let pack = pack_box(tree, window);
    // A grip's holes (plan SK11): clipped out of its box, so a press there
    // reaches the node under it.
    let holes = target::grip_holes(tree, window);
    let in_hole = |id: &str, (cx, cy): (i32, i32)| {
        holes.iter().filter(|(g, ..)| g == id).any(|(_, a, hs)| {
            hs.iter().any(|h| {
                let (x, y) = (a[0] + h[0], a[1] + h[1]);
                2 * x <= cx && cx < 2 * (x + h[2]) && 2 * y <= cy && cy < 2 * (y + h[3])
            })
        })
    };
    let apart = validate::Apart::new(&tree.root);
    let mut all = Vec::new();
    laid_all(&tree.root, pack, &[], &mut all);
    // A target box on a node that never listens catches the press and
    // drops it (the real-app Friends tab: `TabNormalText` over the
    // `TabNormalButton` part that carries the press).
    let mut out: Vec<String> = all
        .iter()
        .filter(|(n, _, _)| n.target.is_some() && !shell_listens(n))
        .map(|(n, b, _)| format!("{} {b:?} serves a target and never listens", n.id))
        .collect();
    let at = |b: [i32; 4], (cx, cy): (i32, i32)| {
        2 * b[0] <= cx && cx < 2 * (b[0] + b[2]) && 2 * b[1] <= cy && cy < 2 * (b[1] + b[3])
    };
    let inside = |a: [i32; 4], b: [i32; 4]| {
        b[0] <= a[0] && a[0] + a[2] <= b[0] + b[2] && b[1] <= a[1] && a[1] + a[3] <= b[1] + b[3]
    };
    // A grip's served box lies under the nodes it yields to (plan SK11),
    // so their press reaches them; a node whose
    // art holds `m`'s art is `m`'s backdrop, under it; where `m`'s art
    // already holds the centre, the pack's stacking decides (rule 4).
    let stack = validate::Stack::new(&tree.root);
    let listening = all
        .iter()
        // A frame node (grip or drag area) is no press control: a grip's
        // band may lie over a drag area (plan SK11 lead decision).
        .filter(|(n, b, _)| shell_listens(n) && !n.frame_node() && b[2] > 0 && b[3] > 0);
    for (l, lb, up) in listening {
        let c = (2 * lb[0] + lb[2], 2 * lb[1] + lb[3]);
        for (m, mb, _) in &all {
            let Some(t) = m.target else { continue };
            // A grip's art takes no press (its band does, plan SK11), so
            // its art holding the centre excuses nothing.
            let grip = m.frame_node();
            let skip = m.id == l.id
                || up.contains(&m.id.as_str())
                || apart.apart(&l.id, &m.id)
                || (!grip && (inside(*mb, *lb) || at(*mb, c)))
                || (grip && (stack.yields(&m.id, &l.id) || in_hole(&m.id, c)))
                // A grip that serves every trigger of `l` (the system menu
                // it takes from a frame strip) answers `l`'s press itself.
                || (grip && !l.triggers.is_empty() && l.triggers.iter().all(|t| m.triggers.contains(t)));
            if skip {
                continue;
            }
            let g = target::outer(*mb, t);
            if at(g, c) {
                out.push(format!("{} {g:?} covers {} {lb:?}", m.id, l.id));
            }
        }
    }
    out
}

/// Plan SK9 (the real-app regression after SK7: a click at the centre of
/// the shown Friends tab of seven packs landed on no listening node): at
/// the centre of every listening node's art box in the eleven built-ins'
/// trees and popups, the only target box is its own or an ancestor's
/// (which it paints over), so the press reaches it.
#[test]
fn no_target_box_covers_another_listening_nodes_centre() {
    let mut found = Vec::new();
    for b in builtin::PACKS {
        let package = package::read(b.bytes).unwrap();
        let m = manifest::served(&package).unwrap();
        for (window, l) in &m.windows {
            let mut trees = Vec::new();
            if let Some(t) = &l.tree {
                trees.push((String::new(), t, target::window(l)));
            }
            for (name, p) in &l.popups {
                let at = target::window(&super::popup::frame(p, l.min_height));
                trees.push((format!(" popup {name}"), &p.tree, at));
            }
            for (popup, tree, at) in trees {
                for c in covered(tree, at) {
                    found.push(format!("{} {window:?}{popup}: {c}", b.id));
                }
            }
        }
    }
    assert_eq!(found.len(), 0, "{}", found.join("\n"));
}

/// Plan SK11: every resize grip of the eleven built-ins is a pointer
/// target: under 24 px it is served a target box, which never lies over the
/// target box of a listening node it stacks above (it may lie under one,
/// which then keeps its press); SpaceCowboy's frame grips (the real app's
/// list) each serve one, the corners 24 x 24.
#[test]
fn every_builtin_grip_is_a_served_target() {
    let mut cowboy = Vec::new();
    for b in builtin::PACKS {
        let package = package::read(b.bytes).unwrap();
        let m = manifest::served(&package).unwrap();
        for (window, l) in &m.windows {
            let mut trees = Vec::new();
            if let Some(t) = &l.tree {
                trees.push((String::new(), t, target::window(l)));
            }
            for (name, p) in &l.popups {
                let at = target::window(&super::popup::frame(p, l.min_height));
                trees.push((format!(" popup {name}"), &p.tree, at));
            }
            for (popup, tree, at) in trees {
                let laid = target::targets(tree, at);
                let stack = validate::Stack::new(&tree.root);
                let apart = validate::Apart::new(&tree.root);
                for g in target::grips(tree, at, &laid) {
                    let (a, r) = (g.laid.art, g.laid.area);
                    // A drag area's pointer area is its art in the window.
                    let Some(edge) = grip_edge(tree, &g.laid.id) else {
                        assert_eq!(Some(r), target::meet(a, [0, 0, at.0, at.1]));
                        assert_ne!(g.holes.len(), 0, "{} {}", b.id, g.laid.id);
                        continue;
                    };
                    // The pointer area is the frame band: 24 px on each
                    // axis it resizes, from the art's dragged side (it lies
                    // in the window), never the art box.
                    assert_eq!(r, target::band(a, edge, at), "{} {}", b.id, g.laid.id);
                    let thick = |ax: usize| r[ax + 2] == validate::HIT;
                    let banded = match edge {
                        Edge::Left | Edge::Right => thick(0),
                        Edge::Top | Edge::Bottom => thick(1),
                        _ => thick(0) && thick(1),
                    };
                    assert!(
                        banded,
                        "{} {}: {r:?} is not a band of {a:?}",
                        b.id, g.laid.id
                    );
                    assert!(
                        target::meet(r, a).is_some(),
                        "{} {}: {r:?} leaves its art {a:?}",
                        b.id,
                        g.laid.id
                    );
                    for u in laid.iter().filter(|u| !apart.apart(&g.laid.id, &u.id)) {
                        // Above `u`, the grip's band meets `u`'s press box
                        // (its target, or the 24 px square on its centre)
                        // only in a hole the stylesheet clips out (its art
                        // takes no press).
                        let (r, o) = (g.laid.area, target::press_box(u.art, u.area));
                        let mut left = target::meet(r, o).map_or(Vec::new(), |m| vec![m]);
                        for h in &g.holes {
                            left = left
                                .into_iter()
                                .flat_map(|p| target::minus(p, *h))
                                .collect();
                        }
                        let over = !left.is_empty() && !stack.yields(&g.laid.id, &u.id);
                        assert!(
                            !over,
                            "{} {window:?}{popup}: grip {} {r:?} over {} {o:?}",
                            b.id, g.laid.id, u.id
                        );
                    }
                    if b.id == "spacecowboy" && popup.is_empty() {
                        cowboy.push((*window, g.laid.id.clone(), g.laid.rule));
                    }
                }
            }
        }
    }
    // SpaceCowboy's four resize edges and its corner grip, in its buddy
    // list and in its chat window alike (`chatwindow.xml` lays the same
    // five; its frame corners and side pieces are drag areas, no control):
    // each band lies on the window's frame side, clear of the small
    // controls.
    for window in [SkinWindow::Main, SkinWindow::Chat] {
        let of: Vec<_> = cowboy.iter().filter(|(w, ..)| *w == window).collect();
        let rule = |id: &str| of.iter().find(|(_, g, _)| g == id).map(|(.., r)| *r);
        assert_eq!(of.len(), 5, "{window:?}: {of:?}");
        for (id, want) in [
            ("ResizeLeft", TargetRule::Size),
            ("ResizeRight", TargetRule::Size),
            ("ResizeUp", TargetRule::Size),
            ("ResizeDown", TargetRule::Size),
            ("BRGripper", TargetRule::Size),
        ] {
            assert_eq!(rule(id), Some(want), "{window:?} {id}: {of:?}");
        }
    }
}

/// The resize edge of the frame node `id` in `tree`: `None` for a drag
/// area.
fn grip_edge(tree: &SkinTree, id: &str) -> Option<Edge> {
    let (n, _) = tree
        .boxes(0, 0)
        .into_iter()
        .find(|(n, _)| n.id == id)
        .unwrap();
    assert!(n.frame_node(), "{id}");
    n.resize_edge()
}

/// The ids of every tab button under `nodes`: each `Tab(_)` node (the
/// Communities clone, `TabDownloadText.Communities`) and its children
/// (`TabNormalButton`, `TabServerButton`, `TabDownloadButton` and the
/// clone's `TabDownloadButton.Communities`).
fn tab_buttons<'a>(nodes: &'a [SkinNode], out: &mut Vec<&'a str>) {
    for n in nodes {
        if matches!(n.role, NodeRole::Tab(_)) {
            out.push(&n.id);
            out.extend(n.children.iter().map(|c| c.id.as_str()));
        }
        tab_buttons(&n.children, out);
    }
}

/// Each tab of `tabs` (id, box) whose centre one of `regions` (a frame
/// node's id, its pointer area and the holes cut from it) takes.
fn tab_centres_taken(
    tabs: &[(&str, [i32; 4])],
    regions: &[(&str, [i32; 4], Vec<[i32; 4]>)],
) -> Vec<String> {
    let inside = |r: [i32; 4], (cx, cy): (i32, i32)| {
        2 * r[0] <= cx && cx < 2 * (r[0] + r[2]) && 2 * r[1] <= cy && cy < 2 * (r[1] + r[3])
    };
    let mut taken = Vec::new();
    for (tab, b) in tabs {
        let c = (2 * b[0] + b[2], 2 * b[1] + b[3]);
        for (id, area, holes) in regions {
            if inside(*area, c) && !holes.iter().any(|h| inside(*h, c)) {
                taken.push(format!("{id} {area:?} takes {tab} {b:?}'s centre"));
            }
        }
    }
    taken
}

/// The tab centres a drag or move region of `tree` (laid in `window`)
/// takes: each frame node's served pointer area ([`target::grips`]), or a
/// drag area's own box in the window when nothing cut it.
fn taken_in(tree: &SkinTree, window: (i32, i32)) -> Vec<String> {
    let boxes = tree.boxes(window.0, window.1);
    let mut ids = Vec::new();
    tab_buttons(&tree.root, &mut ids);
    let tabs: Vec<(&str, [i32; 4])> = boxes
        .iter()
        .filter(|(n, b)| ids.contains(&n.id.as_str()) && b[2] > 0 && b[3] > 0)
        .map(|(n, b)| (n.id.as_str(), *b))
        .collect();
    let laid = target::targets(tree, window);
    let grips = target::grips(tree, window, &laid);
    let mut regions: Vec<(&str, [i32; 4], Vec<[i32; 4]>)> = grips
        .iter()
        .map(|g| (g.laid.id.as_str(), g.laid.area, g.holes.clone()))
        .collect();
    for (n, b) in &boxes {
        if n.drag_area() && !grips.iter().any(|g| g.laid.id == n.id) {
            regions.push((n.id.as_str(), *b, Vec::new()));
        }
    }
    tab_centres_taken(&tabs, &regions)
}

/// Plan SK11 (the real-app hit stack), first found on Onyx: its `TopLeft`
/// (Decor art 83 x 128, `leftDown` drags the window, `doubleClick`
/// maximizes it: a drag area, no resize) lay above the Friends tab's
/// `TabNormalButton` in the pack's order and took the press over its whole
/// art, so a click on the tab grabbed the window. A drag area takes no
/// press over a press control: in every built-in window and popup, no
/// drag or move region's pointer area takes the centre of a tab button
/// (the pack's tabs and the Communities clone).
#[test]
fn no_builtin_drag_area_takes_a_tab_centre() {
    use rekindle_types::dto::skin_action::{SkinAction, SkinEvent};
    let onyx = super::golden_tests::main_layout("onyx");
    let tree = onyx.tree.as_ref().unwrap();
    let top_left = tree.boxes(0, 0);
    let (top_left, _) = top_left.iter().find(|(n, _)| n.id == "TopLeft").unwrap();
    assert!(top_left.drag_area() && top_left.resize_edge().is_none());
    let gestures: Vec<(SkinEvent, SkinAction)> = top_left
        .triggers
        .iter()
        .filter(|t| t.on.pointer())
        .map(|t| (t.on, t.run.clone()))
        .collect();
    assert_eq!(
        gestures,
        [
            (SkinEvent::LeftDown, SkinAction::DragWindow),
            (SkinEvent::DoubleClick, SkinAction::Maximize)
        ]
    );
    let (mut taken, mut tabs) = (Vec::new(), 0);
    for b in builtin::PACKS {
        let package = package::read(b.bytes).unwrap();
        let m = manifest::served(&package).unwrap();
        for (window, l) in &m.windows {
            let mut trees = Vec::new();
            if let Some(t) = &l.tree {
                trees.push((String::new(), t, target::window(l)));
            }
            for (name, p) in &l.popups {
                let at = target::window(&super::popup::frame(p, l.min_height));
                trees.push((format!(" popup {name}"), &p.tree, at));
            }
            for (popup, tree, at) in trees {
                let mut ids = Vec::new();
                tab_buttons(&tree.root, &mut ids);
                tabs += ids.len();
                taken.extend(
                    taken_in(tree, at)
                        .into_iter()
                        .map(|t| format!("{} {window:?}{popup}: {t}", b.id)),
                );
            }
        }
    }
    assert!(tabs > 0, "no built-in tab button was checked");
    assert_eq!(taken.len(), 0, "{}", taken.join("\n"));
}

/// The check above fails when a region takes a tab's centre: a drag area
/// over a tab with no hole at its centre is reported, one cut there is not.
#[test]
fn a_drag_area_over_a_tab_centre_is_reported() {
    let tabs = [("TabNormalButton", [10, 10, 40, 20])];
    let whole = [("TopLeft", [0, 0, 83, 128], Vec::new())];
    assert_eq!(
        tab_centres_taken(&tabs, &whole),
        ["TopLeft [0, 0, 83, 128] takes TabNormalButton [10, 10, 40, 20]'s centre"]
    );
    let edge = [("TopLeft", [0, 0, 83, 128], vec![[10, 25, 40, 5]])];
    assert_eq!(tab_centres_taken(&tabs, &edge).len(), 1);
    let cut = [("TopLeft", [0, 0, 83, 128], vec![[10, 10, 40, 20]])];
    assert_eq!(tab_centres_taken(&tabs, &cut).len(), 0);
}
