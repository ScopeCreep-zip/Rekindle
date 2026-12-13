//! The native-controls lift, as served: in every built-in pack's windows
//! and popups no art-only sibling shown with an engine child window draws
//! above it where its art meets it.

use std::collections::HashMap;

use rekindle_types::dto::skin::SkinManifest;
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode, SkinTree, SlotKey};

use super::super::text_top::{subtree, takes_input};
use super::super::validate::{overlap, Apart};
use super::LARGE;
use crate::{builtin, manifest, package, validate};

/// The engine's child windows, spelled out here (not the lift's own list):
/// the message list, the composer, the Infoview and the buddy list's views.
fn child_window(role: NodeRole) -> bool {
    matches!(
        role,
        NodeRole::Slot(SlotKey::ChatArea | SlotKey::ChatEdit)
            | NodeRole::InfoView
            | NodeRole::View(_)
    )
}

fn served(id: &str) -> SkinManifest {
    let pack = builtin::PACKS.iter().find(|p| p.id == id).unwrap();
    let checked = validate::run(pack.bytes).unwrap();
    let p = package::read(&checked.bytes).unwrap();
    manifest::served(&p).unwrap()
}

/// Every served tree of `m`, named, with the window size it is laid at.
fn trees(m: &SkinManifest) -> Vec<(String, &SkinTree, (i32, i32))> {
    let mut out = Vec::new();
    for (window, layout) in &m.windows {
        if let Some(tree) = &layout.tree {
            out.push((
                format!("{window:?}"),
                tree,
                super::super::target::window(layout),
            ));
        }
        for (name, popup) in &layout.popups {
            out.push((
                format!("{window:?} popup {name}"),
                &popup.tree,
                super::super::titles::popup_window(popup, layout.min_height),
            ));
        }
    }
    out
}

struct Check<'a> {
    boxes: HashMap<&'a str, Vec<[i32; 4]>>,
    apart: Apart<'a>,
}

impl Check<'_> {
    fn meet(&self, a: &str, b: &str) -> bool {
        match (self.boxes.get(a), self.boxes.get(b)) {
            (Some(a), Some(b)) => a.iter().zip(b).any(|(x, y)| overlap(*x, *y)),
            _ => false,
        }
    }
}

/// For each native node under `nodes`, every level of its path: a sibling
/// of the path's node there that is art only, shown with the native node
/// and whose art meets it, stacked at or above the path's node.
fn covered<'a>(
    nodes: &'a [SkinNode],
    path: &mut Vec<(&'a SkinNode, &'a [SkinNode])>,
    check: &Check<'_>,
    out: &mut Vec<String>,
) {
    for n in nodes {
        path.push((n, nodes));
        if child_window(n.role) {
            for &(holder, level) in path.iter() {
                for s in level.iter().filter(|s| s.id != holder.id) {
                    let sub = subtree(s);
                    if sub.iter().any(|x| takes_input(x)) || s.z < holder.z {
                        continue;
                    }
                    let over = sub.iter().find(|x| {
                        x.art.is_some()
                            && !check.apart.apart(&n.id, &x.id)
                            && check.meet(&n.id, &x.id)
                    });
                    if let Some(x) = over {
                        out.push(format!(
                            "{}'s art ({} at z {}) draws over {} ({} at z {})",
                            x.id, s.id, s.z, n.id, holder.id, holder.z
                        ));
                    }
                }
            }
        }
        covered(&n.children, path, check, out);
        path.pop();
    }
}

fn findings(tree: &SkinTree, at: (i32, i32)) -> Vec<String> {
    let mut boxes: HashMap<&str, Vec<[i32; 4]>> = HashMap::new();
    for (w, h) in [at, LARGE] {
        for (n, b) in tree.boxes(w, h) {
            boxes.entry(n.id.as_str()).or_default().push(b);
        }
    }
    let check = Check {
        boxes,
        apart: Apart::new(&tree.root),
    };
    let mut out = Vec::new();
    covered(&tree.root, &mut Vec::new(), &check, &mut out);
    out
}

#[test]
fn no_art_draws_over_an_engine_child_window_in_any_builtin_window_or_popup() {
    let mut found = Vec::new();
    let mut natives = 0;
    for pack in builtin::PACKS {
        let m = served(pack.id);
        for (name, tree, at) in trees(&m) {
            natives += tree
                .root
                .iter()
                .flat_map(subtree)
                .filter(|n| child_window(n.role))
                .count();
            for f in findings(tree, at) {
                found.push(format!("{} {name}: {f}", pack.id));
            }
        }
    }
    assert!(natives > 0, "no engine child window in any built-in");
    assert!(found.is_empty(), "{found:#?}");
}

/// Space Cowboy's `InfoPopup` lays its `ListViewBG` art at `Z` 2 over its
/// `InfoView` at 0 (the pack's `main` popup): the Infoview is served one
/// above that art, and its controls (`JoinButton`, `CloseInfoView`) keep
/// the pack's `Z`.
#[test]
fn space_cowboys_infoview_draws_above_its_list_art_and_below_its_buttons() {
    let m = served("spacecowboy");
    let popup = m
        .windows
        .values()
        .find_map(|l| l.popups.get("InfoPopup"))
        .expect("Space Cowboy serves its InfoPopup");
    let z = |id: &str| {
        popup
            .tree
            .root
            .iter()
            .find(|n| n.id == id)
            .unwrap_or_else(|| panic!("InfoPopup has no root {id}"))
            .z
    };
    assert_eq!(
        (z("ListViewBG"), z("InfoView")),
        (2, 3),
        "the Infoview over the list art"
    );
    // The controls keep the pack's order (each lies outside the Infoview).
    assert_eq!((z("JoinButton"), z("CloseInfoView")), (5, 3));
}

#[test]
fn authored_info_buttons_paint_above_their_holders_in_every_builtin_chat() {
    use rekindle_types::dto::skin::SkinWindow;
    use rekindle_types::dto::skin_action::SkinAction;

    let mut found = 0;
    let mut covered = Vec::new();
    for pack in builtin::PACKS {
        let m = served(pack.id);
        let Some(layout) = m.windows.get(&SkinWindow::Chat) else {
            continue;
        };
        let Some(tree) = &layout.tree else { continue };
        let at = super::super::target::window(layout);
        let boxes = tree.boxes(at.0, at.1);
        for (holder, holder_box) in &boxes {
            if !holder.id.eq_ignore_ascii_case("IVButtonHolder") || holder.art.is_none() {
                continue;
            }
            for (button, button_box) in &boxes {
                if button.role != NodeRole::Button || !overlap(*holder_box, *button_box) {
                    continue;
                }
                if !button.triggers.iter().any(|trigger| {
                    matches!(&trigger.run, SkinAction::LaunchPopup(target)
                        if layout.popups.contains_key(&target.popup))
                }) {
                    continue;
                }
                found += 1;
                assert!(button.art.is_some(), "{}: missing button art", pack.id);
                if button.z <= holder.z {
                    covered.push(format!(
                        "{}: {} z{} under {} z{}",
                        pack.id, button.id, button.z, holder.id, holder.z
                    ));
                }
            }
        }
    }
    assert!(
        found > 0,
        "no authored InfoView button with a painted holder"
    );
    assert!(covered.is_empty(), "{covered:#?}");
}
