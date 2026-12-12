//! Plan P2 (the shell's native views sit above art-only siblings), Linux
//! dom48b: in Symbiosis's authored group chat (407 x 301) a press on the
//! header's Call and Leave reached `WindowDraggerTop`, laid over the whole
//! window. A node takes a press when the shell gives it pointer input: a
//! pointer trigger of its own, or a role that takes input
//! ([`NodeRole::takes_input`], the shell's `takesInput`). Art with neither
//! is `pointer-events: none` and intercepts nothing.

use std::collections::{BTreeMap, BTreeSet};

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SlotKey, ViewKey};

use super::target::{self, grip};
use super::validate::{Apart, Stack};

/// Whether the shell gives `n`'s box pointer input (`data-skin-on`).
fn takes_press(n: &SkinNode) -> bool {
    n.role.takes_input() || n.triggers.iter().any(|t| t.on.pointer())
}

/// Whether the window point `(x, y)` lies in `a`.
fn inside(a: [i32; 4], (x, y): (i32, i32)) -> bool {
    a[0] <= x && x < a[0] + a[2] && a[1] <= y && y < a[1] + a[3]
}

/// Each node's ancestors' ids.
fn lineage<'a>(nodes: &'a [SkinNode], up: &[&'a str], out: &mut BTreeMap<&'a str, Vec<&'a str>>) {
    for n in nodes {
        out.insert(n.id.as_str(), up.to_vec());
        let mut mine = up.to_vec();
        mine.push(n.id.as_str());
        lineage(&n.children, &mine, out);
    }
}

/// Whether `n` moves or sizes the window on a press: a grip, a drag
/// region, or a node whose press drags (the shell's `drags`).
fn frame(n: &SkinNode) -> bool {
    n.frame_node()
        || n.role == NodeRole::Drag
        || n.triggers.iter().any(|t| t.run == SkinAction::DragWindow)
}

/// Over every built-in's chat (a direct or group conversation) and
/// community window, laid as its served stylesheet lays it: a press at the
/// centre of a node that takes one (other than a grip or drag region)
/// reaches it, not a press control above it in the window's stack, nor a
/// grip or drag region whose pointer area, outside its holes, holds that
/// point. Rule 4's check (validate) covers interactive nodes wholly
/// covered; this one adds the slots and views the shell gives input to,
/// and the drag regions. A node's own descendants, and nodes never shown
/// together, never compete. Art with no pointer input is passed over.
#[test]
fn no_node_that_takes_a_press_lies_under_another_in_any_builtin() {
    let mut covered = Vec::new();
    let mut pairs = 0;
    for pack in crate::builtin::PACKS {
        let canonical = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&canonical.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for window in [SkinWindow::Chat, SkinWindow::Community] {
            let Some(layout) = m.windows.get(&window) else {
                continue;
            };
            let Some(tree) = &layout.tree else { continue };
            let at = target::window(layout);
            let laid = target::targets(tree, at);
            let grips = target::grips(tree, at, &laid);
            let stack = Stack::new(&tree.root);
            let apart = Apart::new(&tree.root);
            let mut up = BTreeMap::new();
            lineage(&tree.root, &[], &mut up);
            let pressed: Vec<_> = tree
                .boxes(at.0, at.1)
                .into_iter()
                .filter(|(_, b)| b[2] > 0 && b[3] > 0)
                .collect();
            // What must be reached: a node whose box takes a press, or a
            // slot, whose mounted part takes its own; never a frame node
            // or a strip whose only gesture is the system menu (a grip
            // over it takes that menu, lead ruling).
            let reached = |n: &SkinNode| {
                (takes_press(n) || matches!(n.role, NodeRole::Slot(_)))
                    && !frame(n)
                    && !grip::sys_strip(n)
            };
            for (n, b) in pressed.iter().filter(|(n, _)| reached(n)) {
                let centre = (b[0] + b[2] / 2, b[1] + b[3] / 2);
                for (o, ob) in pressed.iter().filter(|(o, _)| takes_press(o)) {
                    if o.id == n.id
                        || apart.apart(&n.id, &o.id)
                        || up[n.id.as_str()].contains(&o.id.as_str())
                        || up[o.id.as_str()].contains(&n.id.as_str())
                    {
                        continue;
                    }
                    // A frame node takes the press in its pointer area
                    // outside its holes (both in window coordinates); a
                    // drag region with no hole served takes its box.
                    let takes = if o.frame_node() {
                        grips.iter().find(|g| g.laid.id == o.id).map_or_else(
                            || inside(*ob, centre),
                            |g| {
                                inside(g.laid.area, centre)
                                    && !g.holes.iter().any(|h| inside(*h, centre))
                            },
                        )
                    } else {
                        let hit = laid.iter().find(|l| l.id == o.id).map_or(*ob, |l| l.area);
                        stack.above(&o.id, &n.id) && inside(hit, centre)
                    };
                    pairs += usize::from(inside(*ob, centre));
                    if takes {
                        covered.push(format!("{} {window:?}: {} under {}", pack.id, n.id, o.id));
                    }
                }
            }
        }
    }
    assert!(pairs > 0);
    assert_eq!(covered, Vec::<String>::new());
}

/// The shell's `takesInput` and [`NodeRole::takes_input`] name the same
/// roles: the TypeScript list, read from its source, against every role
/// that takes input and every role the built-in trees hold.
#[test]
fn the_shells_takes_input_and_the_roles_agree() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../src/components/skin-tree/nodeQueries.ts"
    ))
    .unwrap();
    let start = src.find("export function takesInput").expect("takesInput");
    let start = start + src[start..].find("return").unwrap();
    let body = &src[start..start + src[start..].find("\n}\n").unwrap()];
    let ts: BTreeSet<&str> = body.split('"').skip(1).step_by(2).collect();
    let kind = |r: NodeRole| {
        serde_json::to_value(r).unwrap()["kind"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let taking = [
        NodeRole::NameField,
        NodeRole::StatusText,
        NodeRole::StatusList,
        NodeRole::MenuBar,
        NodeRole::Views,
        NodeRole::View(ViewKey::Friends),
        NodeRole::AdArea,
        NodeRole::InfoView,
    ];
    assert!(taking.iter().all(|r| r.takes_input()));
    assert!(!NodeRole::Slot(SlotKey::ChatArea).takes_input());
    let rust: BTreeSet<String> = taking.into_iter().map(kind).collect();
    assert_eq!(rust, ts.iter().map(|s| (*s).to_owned()).collect());
    fn walk(nodes: &[SkinNode], out: &mut BTreeSet<NodeRole>) {
        for n in nodes {
            out.insert(n.role);
            walk(&n.children, out);
        }
    }
    let mut roles = BTreeSet::new();
    for pack in crate::builtin::PACKS {
        let canonical = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&canonical.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for layout in m.windows.values() {
            if let Some(tree) = &layout.tree {
                walk(&tree.root, &mut roles);
            }
        }
    }
    for r in roles {
        assert_eq!(r.takes_input(), ts.contains(kind(r).as_str()), "{r:?}");
    }
}

/// Rounding to a CSS pixel must keep the centre inside the target. Check
/// the artwork centre when a caption's target crosses an edge of its art.
#[test]
fn authored_conversation_caption_centres_reach_their_own_target() {
    let mut missed = Vec::new();
    for pack in crate::builtin::PACKS {
        let package = crate::package::read(pack.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for window in [SkinWindow::Chat, SkinWindow::Community] {
            let layout = &m.windows[&window];
            let Some(tree) = &layout.tree else { continue };
            let at = target::window(layout);
            for (node, art) in tree.boxes(at.0, at.1) {
                if !matches!(node.role, NodeRole::WindowButton(_)) {
                    continue;
                }
                let hit = node.target.map_or(art, |t| target::outer(art, t));
                let displayed = if target::meet(art, hit) == Some(art) {
                    hit
                } else {
                    art
                };
                let centre = (
                    displayed[0] + (displayed[2] + 1) / 2,
                    displayed[1] + (displayed[3] + 1) / 2,
                );
                if !inside(hit, centre) {
                    missed.push(format!(
                        "{} {window:?}: {} at {centre:?} outside {hit:?}",
                        pack.id, node.id
                    ));
                }
            }
        }
    }
    assert_eq!(missed, Vec::<String>::new());
}
