//! A pressable node that draws words holds the art its parts draw (plan
//! SK2-P1, rule 3: a node lies inside its parent's box).
//!
//! The Communities control cloned from a text-drawn tab
//! ([`super::place`]: Onyx's, Simple X's and Space Cowboy's
//! `TabDownloadText`) takes the press its copied button carried, and that
//! button stays its `Part` for art and state. The pack laid the button a
//! few pixels wider and taller than the text box, so the control's own box
//! (its press, focus ring and accessible box) left part of the drawn button
//! outside it, and its parts overflowed the box the shell lays its words in
//! (the real-app audit's "text that neither fits nor ellipsizes": the
//! control's scroll width ran past its client width).
//!
//! The node grows to the union of its own box and its parts' boxes, its
//! anchor kept; each child keeps its place in the window and the art its
//! own size (a stretching node, Classic's, gives up its insets instead).
//! The words are centred in the grown box, as the pack centred
//! them in the button they label. A strip holding the node grows with it,
//! or a stretching strip widens the window's minimum ([`super::place`]'s
//! fit).

use rekindle_types::dto::skin::WindowLayout;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree};

use super::target::listens;

/// One node to grow: its id, its box, the box it grows to and its parent's.
struct Hold {
    id: String,
    old: [i32; 4],
    new: [i32; 4],
    parent: [i32; 4],
}

/// Grows every pressable worded node in `layout`'s tree and popups to hold
/// its parts (see the module doc), laid at each tree's served minimum.
pub fn serve(layout: &mut WindowLayout) {
    let at = super::target::window(layout);
    let main: Vec<String> = layout
        .tree
        .as_mut()
        .map_or_else(Vec::new, |tree| grow(tree, at));
    for id in &main {
        super::place::fit_placed(layout, None, Some(id), None);
    }
    let min_height = layout.min_height;
    let keys: Vec<String> = layout.popups.keys().cloned().collect();
    for key in keys {
        let Some(popup) = layout.popups.get_mut(&key) else {
            continue;
        };
        let at = super::target::window(&super::popup::frame(popup, min_height));
        let held = grow(&mut popup.tree, at);
        for id in &held {
            super::place::fit_placed(layout, Some(&key), Some(id), None);
        }
    }
}

/// The nodes of `tree` laid in `at` that grow, grown; their ids.
fn grow(tree: &mut SkinTree, at: (i32, i32)) -> Vec<String> {
    let holds = plan(tree, at);
    for h in &holds {
        if let Some(n) = super::place::find_mut(&mut tree.root, &|n| n.id == h.id) {
            apply(n, h);
        }
    }
    holds.into_iter().map(|h| h.id).collect()
}

fn plan(tree: &SkinTree, at: (i32, i32)) -> Vec<Hold> {
    let boxes = tree.boxes(at.0, at.1);
    let of = |n: &SkinNode| {
        boxes
            .iter()
            .find(|(m, _)| std::ptr::eq(*m, n))
            .map(|(_, b)| *b)
    };
    let o = tree.outsets;
    let pack = [
        i32::from(o.left),
        i32::from(o.top),
        at.0 - i32::from(o.left) - i32::from(o.right),
        at.1 - i32::from(o.top) - i32::from(o.bottom),
    ];
    let mut out = Vec::new();
    let mut stack: Vec<(&SkinNode, [i32; 4])> = tree.root.iter().map(|n| (n, pack)).collect();
    while let Some((n, parent)) = stack.pop() {
        let Some(b) = of(n) else { continue };
        stack.extend(n.children.iter().map(|c| (c, b)));
        if !(listens(n) && n.label.is_some()) || b[2] <= 0 || b[3] <= 0 {
            continue;
        }
        let new = n
            .children
            .iter()
            .filter(|c| c.role == NodeRole::Part)
            .filter_map(of)
            .filter(|c| c[2] > 0 && c[3] > 0)
            .fold(b, across);
        if new != b && growable(&n.x) {
            out.push(Hold {
                id: n.id.clone(),
                old: b,
                new,
                parent,
            });
        }
    }
    out
}

/// A fixed span grows about its anchor; a stretch, by its insets.
const fn growable(span: &NodeSpan) -> bool {
    matches!(span, NodeSpan::Fixed { .. } | NodeSpan::Stretch { .. })
}

/// `a` grown along x to hold `b`.
fn across(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    let (x0, x1) = (a[0].min(b[0]), (a[0] + a[2]).max(b[0] + b[2]));
    [x0, a[1], x1 - x0, a[3]]
}

/// Grows `n` to `h.new` along x and keeps each child where it lies in the
/// window.
fn apply(n: &mut SkinNode, h: &Hold) {
    let (old0, old1) = (h.old[0], h.old[0] + h.old[2]);
    let (new0, new1) = (h.new[0], h.new[0] + h.new[2]);
    let (before, after) = (old0 - new0, new1 - old1);
    if let NodeSpan::Stretch { start, end } = &mut n.x {
        // Classic's clone stretches to its strip's end: its insets give.
        let by = |o: &mut i16, d: i32| {
            *o = i16::try_from(i32::from(*o) - d).unwrap_or(*o);
        };
        by(start, before);
        by(end, after);
    } else {
        n.x = super::place::regrow(n.x.clone(), h.parent[2], new0 - h.parent[0], new1 - new0);
    }
    // Its children keep their place in the window: the start moved
    // `before` px earlier and the end `after` px later.
    for c in &mut n.children {
        shift(&mut c.x, before, after);
    }
}

/// `span` in a parent grown `before` px at its start and `after` px at its
/// end, kept where it lay.
fn shift(span: &mut NodeSpan, before: i32, after: i32) {
    let by = |o: &mut i16, d: i32| {
        *o = i16::try_from(i32::from(*o) + d).unwrap_or(*o);
    };
    match span {
        NodeSpan::Fixed { at, .. } | NodeSpan::Share { at, .. } => match at {
            Anchor::Start(o) => by(o, before),
            Anchor::End(o) => by(o, after),
            Anchor::Centre {
                before: b,
                after: a,
                ..
            } => {
                // Centred in the parent widened by `b` and `a`: the same frame
                // after the parent grows by `before` and `after`.
                by(b, -before);
                by(a, -after);
            }
            Anchor::After { .. } => {}
        },
        NodeSpan::Stretch { start, end } => {
            by(start, before);
            by(end, after);
        }
    }
}

#[cfg(test)]
#[path = "place_hold_tests.rs"]
mod tests;
