//! Every built-in's pressable worded nodes hold their parts' art along the
//! line their words lie on (x), in every window and popup, at the served
//! minimum, a default and a large window (Linux skins-a11y: Onyx's, Simple
//! X's and Space Cowboy's Communities control ran 2-4 px narrower than the
//! button it draws, so its scroll width passed its client width).

use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree};

use crate::skin_tree::target::{self, listens};
use crate::{builtin, manifest, package};

/// Every built-in's served trees with the window each is laid in.
fn trees() -> Vec<(String, SkinTree, (i32, i32))> {
    let mut out = Vec::new();
    for pack in &builtin::PACKS {
        let p = package::read(pack.bytes).unwrap();
        let m = manifest::served(&p).unwrap();
        for (w, l) in &m.windows {
            if let Some(tree) = &l.tree {
                out.push((
                    format!("{} {w:?}", pack.id),
                    tree.clone(),
                    target::window(l),
                ));
            }
            for (name, popup) in &l.popups {
                let at = target::window(&crate::skin_tree::popup::frame(popup, l.min_height));
                out.push((
                    format!("{} {w:?} popup {name}", pack.id),
                    popup.tree.clone(),
                    at,
                ));
            }
        }
    }
    out
}

/// Where a part of `n` laid at `b` reaches past `b` along x in `boxes`.
fn outside(n: &SkinNode, b: [i32; 4], boxes: &[(&SkinNode, [i32; 4])]) -> Vec<String> {
    n.children
        .iter()
        .filter(|c| c.role == NodeRole::Part)
        .filter_map(|c| {
            let (_, p) = boxes.iter().find(|(m, _)| std::ptr::eq(*m, c))?;
            let out = p[2] > 0 && p[3] > 0 && (p[0] < b[0] || p[0] + p[2] > b[0] + b[2]);
            out.then(|| format!("{} {p:?}", c.id))
        })
        .collect()
}

#[test]
fn every_pressable_worded_node_holds_its_parts() {
    let mut checked = 0;
    let mut found = Vec::new();
    for (at, tree, min) in trees() {
        for size in [min, (min.0.max(400), min.1.max(600)), (1350, 975)] {
            let boxes = tree.boxes(size.0, size.1);
            for (n, b) in &boxes {
                if !(listens(n) && n.label.is_some()) {
                    continue;
                }
                checked += 1;
                let parts = outside(n, *b, &boxes);
                if !parts.is_empty() {
                    found.push(format!("{at} {size:?}: {} {b:?} parts {parts:?}", n.id));
                }
            }
        }
    }
    assert!(checked >= 30, "only {checked} worded presses checked");
    assert!(found.is_empty(), "{}\n{}", found.len(), found.join("\n"));
}
